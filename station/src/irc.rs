use std::io;

use smol::io::{AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt};
use thiserror::Error;

pub const MAX_OUTGOING_LINE_LEN: usize = 1024;
pub const MAX_INCOMING_LINE_LEN: usize = 4096;
pub const MAX_MESSAGE_LEN: usize = 512;

const MAX_PARAMS: usize = 15;

#[derive(Debug, Error)]
pub enum ProtocolError {
    #[error("IRC line exceeds the permitted length")]
    LineTooLong,

    #[error("IRC line contains invalid UTF-8")]
    InvalidUtf8,

    #[error("Invalid IRC message")]
    InvalidMessage,

    #[error("IRC connection ended during a frame")]
    IncompleteFrame,

    #[error("IRC I/O error: {0}")]
    Io(#[from] io::Error),
}

pub type Result<T> = std::result::Result<T, ProtocolError>;

#[derive(Debug, PartialEq, Eq)]
pub struct Message<'a> {
    pub prefix: Option<&'a str>,
    pub command: &'a str,
    pub params: Vec<&'a str>,
}

impl<'a> Message<'a> {
    pub fn parse(line: &'a str) -> Result<Self> {
        if line.is_empty() || line.bytes().any(|b| matches!(b, b'\0' | b'\r' | b'\n')) {
            return Err(ProtocolError::InvalidMessage)
        }

        let mut rest = line;

        let prefix = if let Some(value) = rest.strip_prefix(':') {
            let (prefix, remaining) = value.split_once(' ').ok_or(ProtocolError::InvalidMessage)?;

            if prefix.is_empty() {
                return Err(ProtocolError::InvalidMessage)
            }

            rest = remaining.trim_start_matches(' ');
            Some(prefix)
        } else {
            None
        };

        let (command, remaining) = rest.split_once(' ').unwrap_or((rest, ""));

        let valid_command = !command.is_empty() &&
            (command.bytes().all(|b| b.is_ascii_alphabetic()) ||
                (command.len() == 3 && command.bytes().all(|b| b.is_ascii_digit())));

        if !valid_command {
            return Err(ProtocolError::InvalidMessage)
        }

        let mut params = Vec::new();
        rest = remaining.trim_start_matches(' ');

        while !rest.is_empty() {
            if params.len() >= MAX_PARAMS {
                return Err(ProtocolError::InvalidMessage)
            }

            if let Some(trailing) = rest.strip_prefix(':') {
                params.push(trailing);
                break
            }

            let (param, remaining) = rest.split_once(' ').unwrap_or((rest, ""));

            params.push(param);
            rest = remaining.trim_start_matches(' ');
        }

        Ok(Self { prefix, command, params })
    }

    pub fn is_command(&self, command: &str) -> bool {
        self.command.eq_ignore_ascii_case(command)
    }

    pub fn sender_nick(&self) -> Option<&'a str> {
        let prefix = self.prefix?;

        let nick = prefix.split(['!', '@']).next()?;

        if nick.is_empty() {
            return None
        }

        Some(nick)
    }

    pub fn channel_message(&self) -> Option<ChannelMessage<'a>> {
        if !self.is_command("PRIVMSG") {
            return None
        }

        let [channel, body] = self.params.as_slice() else { return None };

        if !channel.starts_with('#') || channel.len() < 2 {
            return None
        }

        Some(ChannelMessage { nickname: self.sender_nick()?, channel, body })
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ChannelMessage<'a> {
    pub nickname: &'a str,
    pub channel: &'a str,
    pub body: &'a str,
}

pub struct FrameReader<R> {
    reader: R,
    bytes: Vec<u8>,
}

impl<R> FrameReader<R>
where
    R: AsyncBufRead + Unpin,
{
    pub fn new(reader: R) -> Self {
        Self { reader, bytes: Vec::with_capacity(256) }
    }

    /// Read a bounded IRC frame, preserving partial data across cancellation.
    pub async fn read_frame(&mut self) -> Result<Option<String>> {
        loop {
            let (consumed, complete) = {
                let available = self.reader.fill_buf().await?;

                if available.is_empty() {
                    if self.bytes.is_empty() {
                        return Ok(None)
                    }

                    return Err(ProtocolError::IncompleteFrame)
                }

                let newline = available.iter().position(|b| *b == b'\n');
                let take = newline.map_or(available.len(), |index| index + 1);

                if self.bytes.len().saturating_add(take) > MAX_INCOMING_LINE_LEN {
                    return Err(ProtocolError::LineTooLong)
                }

                self.bytes.extend_from_slice(&available[..take]);

                (take, newline.is_some())
            };

            self.reader.consume(consumed);

            if complete {
                self.bytes.pop();

                if self.bytes.last() == Some(&b'\r') {
                    self.bytes.pop();
                }

                let line = String::from_utf8(std::mem::take(&mut self.bytes))
                    .map_err(|_| ProtocolError::InvalidUtf8)?;

                return Ok(Some(line))
            }
        }
    }
}

/// Read one bounded IRC frame from a buffered stream.
///
/// Returns None when the connection closes between frames.
/// Accepts CRLF and LF line endings.
pub async fn read_frame<R>(reader: &mut R) -> Result<Option<String>>
where
    R: AsyncRead + Unpin,
{
    let mut bytes = Vec::with_capacity(256);
    let mut byte = [0u8; 1];

    loop {
        let count = reader.read(&mut byte).await?;

        if count == 0 {
            if bytes.is_empty() {
                return Ok(None)
            }

            return Err(ProtocolError::IncompleteFrame)
        }

        if bytes.len() >= MAX_INCOMING_LINE_LEN {
            return Err(ProtocolError::LineTooLong)
        }

        bytes.push(byte[0]);

        if byte[0] == b'\n' {
            bytes.pop();

            if bytes.last() == Some(&b'\r') {
                bytes.pop();
            }

            let line = String::from_utf8(bytes).map_err(|_| ProtocolError::InvalidUtf8)?;

            return Ok(Some(line))
        }
    }
}

/// Encode a command as a single IRC frame.
pub fn encode_frame(line: &str) -> Result<Vec<u8>> {
    if line.len() > MAX_OUTGOING_LINE_LEN - 2 {
        return Err(ProtocolError::LineTooLong)
    }

    Message::parse(line)?;

    let mut frame = Vec::with_capacity(line.len() + 2);
    frame.extend_from_slice(line.as_bytes());
    frame.extend_from_slice(b"\r\n");

    Ok(frame)
}

/// Construct a bounded channel message.
pub fn encode_privmsg(channel: &str, body: &str) -> Result<Vec<u8>> {
    if channel.len() < 2 ||
        !channel.starts_with('#') ||
        channel.starts_with("##") ||
        !channel.bytes().all(|b| b.is_ascii_graphic() && b != b',') ||
        body.trim().is_empty()
    {
        return Err(ProtocolError::InvalidMessage)
    }

    if body.len() > MAX_MESSAGE_LEN {
        return Err(ProtocolError::LineTooLong)
    }

    encode_frame(&format!("PRIVMSG {channel} :{body}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_channel_message() {
        let message = Message::parse(":alice!user@host PRIVMSG #music :hello world").unwrap();

        assert_eq!(
            message.channel_message(),
            Some(ChannelMessage { nickname: "alice", channel: "#music", body: "hello world" })
        );
    }

    #[test]
    fn parses_nickname_only_prefix() {
        let message = Message::parse(":alice PRIVMSG #music :hello").unwrap();

        assert_eq!(message.sender_nick(), Some("alice"));
    }

    #[test]
    fn parses_welcome_numeric() {
        let message = Message::parse(":irc.dark.fi 001 radiobot :Welcome").unwrap();

        assert!(message.is_command("001"));
        assert_eq!(message.params, vec!["radiobot", "Welcome"]);
    }

    #[test]
    fn parses_ping_without_prefix() {
        let message = Message::parse("PING :darkirc").unwrap();

        assert_eq!(message.prefix, None);
        assert!(message.is_command("PING"));
        assert_eq!(message.params, vec!["darkirc"]);
    }

    #[test]
    fn parses_capability_ack() {
        let message = Message::parse("CAP radiobot ACK :no-autojoin").unwrap();

        assert!(message.is_command("CAP"));
        assert_eq!(message.params, vec!["radiobot", "ACK", "no-autojoin"]);
    }

    #[test]
    fn preserves_trailing_parameter() {
        let message = Message::parse(":alice PRIVMSG #music :hello  world: test ").unwrap();

        assert_eq!(message.params[1], "hello  world: test ");
    }

    #[test]
    fn preserves_empty_trailing_parameter() {
        let message = Message::parse(":alice PRIVMSG #music :").unwrap();

        assert_eq!(message.params, vec!["#music", ""]);
    }

    #[test]
    fn rejects_private_messages_as_channel_messages() {
        let message = Message::parse(":alice PRIVMSG radiobot :hello").unwrap();

        assert!(message.channel_message().is_none());
    }

    #[test]
    fn rejects_malformed_messages() {
        for line in ["", ":", ":alice", ": PRIVMSG", "12", "PING\r\nJOIN"] {
            assert!(Message::parse(line).is_err());
        }
    }

    #[test]
    fn rejects_excessive_parameters() {
        let line = format!("COMMAND{}", " x".repeat(16));

        assert!(Message::parse(&line).is_err());
    }

    #[test]
    fn encodes_crlf_frame() {
        assert_eq!(encode_frame("PING :darkirc").unwrap(), b"PING :darkirc\r\n");
    }

    #[test]
    fn rejects_command_injection() {
        assert!(encode_frame("PING :test\r\nJOIN #general").is_err());

        assert!(encode_privmsg("#music", "hello\r\nJOIN #general").is_err());
    }

    #[test]
    fn encodes_channel_message() {
        assert_eq!(
            encode_privmsg("#music", "hello world").unwrap(),
            b"PRIVMSG #music :hello world\r\n"
        );
    }

    #[test]
    fn rejects_invalid_channel_targets() {
        for channel in ["", "#", "##music", "#music,#general", "alice"] {
            assert!(encode_privmsg(channel, "hello").is_err());
        }
    }

    #[test]
    fn enforces_message_body_limit() {
        assert!(encode_privmsg("#music", &"a".repeat(512)).is_ok());
        assert!(encode_privmsg("#music", &"a".repeat(513)).is_err());
    }

    #[test]
    fn enforces_outgoing_frame_limit() {
        let line = format!("PING :{}", "a".repeat(MAX_OUTGOING_LINE_LEN - 8));

        assert_eq!(encode_frame(&line).unwrap().len(), MAX_OUTGOING_LINE_LEN);

        assert!(encode_frame(&(line + "a")).is_err());
    }

    #[test]
    fn reads_multiple_frames() {
        smol::block_on(async {
            let mut input = &b"PING :one\r\nPING :two\n"[..];

            assert_eq!(read_frame(&mut input).await.unwrap(), Some("PING :one".into()));

            assert_eq!(read_frame(&mut input).await.unwrap(), Some("PING :two".into()));

            assert_eq!(read_frame(&mut input).await.unwrap(), None);
        });
    }

    #[test]
    fn rejects_incomplete_frame() {
        smol::block_on(async {
            let mut input = &b"PING :unfinished"[..];

            assert!(matches!(read_frame(&mut input).await, Err(ProtocolError::IncompleteFrame)));
        });
    }

    #[test]
    fn rejects_invalid_utf8() {
        smol::block_on(async {
            let mut input = &b"PING :\xff\r\n"[..];

            assert!(matches!(read_frame(&mut input).await, Err(ProtocolError::InvalidUtf8)));
        });
    }

    #[test]
    fn enforces_incoming_frame_limit() {
        smol::block_on(async {
            let mut data = vec![b'a'; MAX_INCOMING_LINE_LEN - 1];
            data.push(b'\n');

            let mut input = data.as_slice();

            assert!(read_frame(&mut input).await.is_ok());

            let mut data = vec![b'a'; MAX_INCOMING_LINE_LEN];
            data.push(b'\n');

            let mut input = data.as_slice();

            assert!(matches!(read_frame(&mut input).await, Err(ProtocolError::LineTooLong)));
        });
    }
}
