use std::{io, time::Duration};

use smol::{
    future,
    io::{AsyncWriteExt, BufReader},
    net::TcpStream,
    Timer,
};
use thiserror::Error;

use crate::irc::{encode_frame, FrameReader, Message, ProtocolError};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const REGISTRATION_TIMEOUT: Duration = Duration::from_secs(30);
const WRITE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Debug, Error)]
pub enum TransportError {
    #[error("IRC transport I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("IRC protocol error: {0}")]
    Protocol(#[from] ProtocolError),

    #[error("IRC connection closed")]
    Disconnected,

    #[error("IRC operation timed out: {0}")]
    Timeout(&'static str),

    #[error("IRC server rejected registration: {0}")]
    RegistrationRejected(String),

    #[error("IRC server does not support required radio capabilities")]
    MissingCapability,

    #[error("IRC server rejected channel join: {0}")]
    JoinRejected(String),

    #[error("IRC session left its configured channel")]
    ChannelLeft,

    #[error("Received channel message before join confirmation")]
    UnexpectedChannelMessage,
}

pub type Result<T> = std::result::Result<T, TransportError>;

pub struct Connection {
    reader: FrameReader<BufReader<TcpStream>>,
    writer: TcpStream,
}

impl Connection {
    pub async fn connect(server: &str) -> Result<Self> {
        let stream = future::race(async { Ok(TcpStream::connect(server).await?) }, async {
            Timer::after(CONNECT_TIMEOUT).await;
            Err(TransportError::Timeout("connect"))
        })
        .await?;

        Ok(Self { reader: FrameReader::new(BufReader::new(stream.clone())), writer: stream })
    }

    pub async fn send(&mut self, line: &str) -> Result<()> {
        let frame = encode_frame(line)?;

        future::race(
            async {
                self.writer.write_all(&frame).await?;
                self.writer.flush().await?;

                Ok(())
            },
            async {
                Timer::after(WRITE_TIMEOUT).await;
                Err(TransportError::Timeout("write"))
            },
        )
        .await
    }

    pub async fn receive(&mut self) -> Result<String> {
        self.reader.read_frame().await?.ok_or(TransportError::Disconnected)
    }

    pub async fn register(&mut self, nickname: &str, username: &str) -> Result<()> {
        future::race(self.register_inner(nickname, username), async {
            Timer::after(REGISTRATION_TIMEOUT).await;
            Err(TransportError::Timeout("registration"))
        })
        .await
    }

    async fn register_inner(&mut self, nickname: &str, username: &str) -> Result<()> {
        self.send("CAP LS 302").await?;

        loop {
            let line = self.receive().await?;
            let message = Message::parse(&line)?;

            if self.handle_ping(&message).await? {
                continue
            }

            check_registration_error(&message)?;

            if message.is_command("CAP") {
                if let [_, "LS", capabilities] = message.params.as_slice() {
                    if !["no-autojoin", "no-history"].iter().all(|required| {
                        capabilities.split_ascii_whitespace().any(|cap| cap == *required)
                    }) {
                        return Err(TransportError::MissingCapability)
                    }

                    break
                }
            }
        }

        self.send("CAP REQ :no-autojoin no-history").await?;

        loop {
            let line = self.receive().await?;
            let message = Message::parse(&line)?;

            if self.handle_ping(&message).await? {
                continue
            }

            check_registration_error(&message)?;

            if message.is_command("CAP") {
                match message.params.as_slice() {
                    [_, "ACK", capabilities]
                        if ["no-autojoin", "no-history"].iter().all(|required| {
                            capabilities.split_ascii_whitespace().any(|cap| cap == *required)
                        }) =>
                    {
                        break
                    }

                    [_, "NAK", _] => return Err(TransportError::MissingCapability),

                    _ => {}
                }
            }
        }

        self.send(&format!("NICK {nickname}")).await?;

        self.send(&format!("USER {username} 0 * :Community Radio")).await?;

        self.send("CAP END").await?;

        loop {
            let line = self.receive().await?;
            let message = Message::parse(&line)?;

            if self.handle_ping(&message).await? {
                continue
            }

            check_registration_error(&message)?;

            if message.is_command("001") {
                return Ok(())
            }
        }
    }

    pub async fn join(&mut self, channel: &str) -> Result<()> {
        self.send(&format!("JOIN {channel}")).await
    }

    pub async fn handle_ping(&mut self, message: &Message<'_>) -> Result<bool> {
        if !message.is_command("PING") {
            return Ok(false)
        }

        let [token] = message.params.as_slice() else {
            return Err(ProtocolError::InvalidMessage.into())
        };

        self.send(&format!("PONG :{token}")).await?;

        Ok(true)
    }
}

fn check_registration_error(message: &Message<'_>) -> Result<()> {
    if matches!(
        message.command,
        "431" | "432" | "433" | "436" | "451" | "461" | "462" | "464" | "465" | "ERROR"
    ) {
        return Err(TransportError::RegistrationRejected(message.command.to_owned()))
    }

    Ok(())
}
