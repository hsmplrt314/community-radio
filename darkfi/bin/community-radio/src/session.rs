use std::time::{Duration, Instant};

use smol::{future, Timer};

use crate::{
    heartbeat::{Heartbeat, HeartbeatAction},
    irc::{encode_privmsg, Message, ProtocolError},
    transport::{Connection, Result, TransportError},
};

const JOIN_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IncomingMessage {
    pub nickname: String,
    pub channel: String,
    pub body: String,
}

pub struct Session {
    connection: Connection,
    nickname: String,
    channel: String,
    joined_channels: Vec<String>,
    pending_messages: std::collections::VecDeque<IncomingMessage>,
    heartbeat: Heartbeat,
}

impl Session {
    pub async fn connect(
        server: &str,
        nickname: &str,
        username: &str,
        channel: &str,
    ) -> Result<Self> {
        let mut connection = Connection::connect(server).await?;

        connection.register(nickname, username).await?;
        connection.join(channel).await?;

        let mut session = Self {
            connection,
            nickname: nickname.to_owned(),
            channel: channel.to_owned(),
            joined_channels: vec![channel.to_owned()],
            pending_messages: std::collections::VecDeque::new(),
            heartbeat: Heartbeat::default(),
        };

        session.wait_for_join().await?;
        session.heartbeat = Heartbeat::default();

        Ok(session)
    }

    pub async fn join_channel(&mut self, channel: &str) -> Result<()> {
        if self.joined_channels.iter().any(|joined| joined == channel) {
            return Ok(())
        }

        self.connection.join(channel).await?;

        future::race(self.wait_for_additional_join(channel), async {
            Timer::after(JOIN_TIMEOUT).await;
            Err(TransportError::Timeout("additional channel join"))
        })
        .await?;

        self.joined_channels.push(channel.to_owned());

        Ok(())
    }

    async fn wait_for_additional_join(&mut self, channel: &str) -> Result<()> {
        loop {
            let line = self.connection.receive().await?;
            let message = Message::parse(&line)?;

            if self.connection.handle_ping(&message).await? {
                continue
            }

            if matches!(
                message.command,
                "403" | "405" | "461" | "471" | "473" | "474" | "475" | "476" | "477" | "ERROR"
            ) {
                return Err(TransportError::JoinRejected(message.command.to_owned()))
            }

            if message.is_command("JOIN") &&
                message.sender_nick() == Some(self.nickname.as_str()) &&
                message.params.as_slice() == [channel]
            {
                return Ok(())
            }

            if let Some(incoming) = message.channel_message() {
                if self.joined_channels.iter().any(|joined| joined == incoming.channel) &&
                    incoming.nickname != self.nickname
                {
                    if self.pending_messages.len() >= 1024 {
                        return Err(TransportError::UnexpectedChannelMessage)
                    }

                    self.pending_messages.push_back(IncomingMessage {
                        nickname: incoming.nickname.to_owned(),
                        channel: incoming.channel.to_owned(),
                        body: incoming.body.to_owned(),
                    });
                }
            }
        }
    }

    async fn wait_for_join(&mut self) -> Result<()> {
        future::race(self.wait_for_join_inner(), async {
            Timer::after(JOIN_TIMEOUT).await;
            Err(TransportError::Timeout("channel join"))
        })
        .await
    }

    async fn wait_for_join_inner(&mut self) -> Result<()> {
        loop {
            let line = self.connection.receive().await?;
            let message = Message::parse(&line)?;

            if self.connection.handle_ping(&message).await? {
                continue
            }

            if matches!(
                message.command,
                "403" | "405" | "461" | "471" | "473" | "474" | "475" | "476" | "477" | "ERROR"
            ) {
                return Err(TransportError::JoinRejected(message.command.to_owned()))
            }

            if message.is_command("JOIN") &&
                message.sender_nick() == Some(self.nickname.as_str()) &&
                message.params.as_slice() == [self.channel.as_str()]
            {
                return Ok(())
            }

            if let Some(incoming) = message.channel_message() {
                if incoming.channel == self.channel {
                    return Err(TransportError::UnexpectedChannelMessage)
                }
            }
        }
    }

    pub fn set_heartbeat(&mut self, interval: Duration, timeout: Duration) {
        self.heartbeat = Heartbeat::new(interval, timeout);
    }

    pub async fn next_message(&mut self) -> Result<IncomingMessage> {
        loop {
            if let Some(message) = self.poll_message(Duration::from_secs(1)).await? {
                return Ok(message)
            }
        }
    }

    pub async fn poll_message(&mut self, interval: Duration) -> Result<Option<IncomingMessage>> {
        if let Some(message) = self.pending_messages.pop_front() {
            return Ok(Some(message))
        }

        let poll_deadline = Instant::now() + interval;

        loop {
            match self.heartbeat.poll(Instant::now()) {
                HeartbeatAction::Wait => {}

                HeartbeatAction::Ping(token) => {
                    self.connection.send(&format!("PING {token}")).await?;
                }

                HeartbeatAction::Timeout => return Err(TransportError::Timeout("heartbeat")),
            }

            if Instant::now() >= poll_deadline {
                return Ok(None)
            }

            let deadline = self.heartbeat.deadline().min(poll_deadline);

            let received = future::race(async { Some(self.connection.receive().await) }, async {
                Timer::at(deadline).await;
                None
            })
            .await;

            let Some(received) = received else { continue };

            let line = received?;
            let message = Message::parse(&line)?;

            if self.connection.handle_ping(&message).await? {
                continue
            }

            if message.is_command("PONG") {
                if let Some(token) = message.params.last() {
                    self.heartbeat.acknowledge(token, Instant::now());
                }

                continue
            }

            if message.is_command("ERROR") {
                return Err(TransportError::Disconnected)
            }

            if message.is_command("PART") &&
                message.sender_nick() == Some(self.nickname.as_str()) &&
                message.params.first().is_some_and(|channel| {
                    self.joined_channels.iter().any(|joined| joined == channel)
                })
            {
                return Err(TransportError::ChannelLeft)
            }

            let Some(incoming) = message.channel_message() else { continue };

            if !self.joined_channels.iter().any(|channel| channel == incoming.channel) ||
                incoming.nickname == self.nickname
            {
                continue
            }

            return Ok(Some(IncomingMessage {
                nickname: incoming.nickname.to_owned(),
                channel: incoming.channel.to_owned(),
                body: incoming.body.to_owned(),
            }))
        }
    }

    pub async fn send_message(&mut self, body: &str) -> Result<()> {
        let channel = self.channel.clone();

        self.send_to(&channel, body).await
    }

    pub async fn send_to(&mut self, channel: &str, body: &str) -> Result<()> {
        if !self.joined_channels.iter().any(|joined| joined == channel) {
            return Err(TransportError::ChannelLeft)
        }

        let frame = encode_privmsg(channel, body)?;

        let line = std::str::from_utf8(&frame).map_err(|_| ProtocolError::InvalidUtf8)?;

        let line = line.strip_suffix("\r\n").ok_or(ProtocolError::InvalidMessage)?;

        self.connection.send(line).await
    }

    pub fn channel(&self) -> &str {
        &self.channel
    }

    pub fn nickname(&self) -> &str {
        &self.nickname
    }
}
