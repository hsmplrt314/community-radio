use std::time::{Duration, Instant};

use smol::Timer;
use tracing::{info, warn};

use crate::{
    session::{IncomingMessage, Session},
    transport::Result,
};

const INITIAL_RETRY_DELAY: Duration = Duration::from_secs(1);
const MAX_RETRY_DELAY: Duration = Duration::from_secs(60);
const STABLE_CONNECTION_TIME: Duration = Duration::from_secs(60);

#[derive(Debug)]
pub struct Backoff {
    delay: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self { delay: INITIAL_RETRY_DELAY }
    }
}

impl Backoff {
    pub fn next_delay(&mut self) -> Duration {
        let delay = self.delay;
        self.delay = (self.delay * 2).min(MAX_RETRY_DELAY);

        delay
    }

    pub fn reset(&mut self) {
        self.delay = INITIAL_RETRY_DELAY;
    }
}

pub struct Supervisor {
    server: String,
    nickname: String,
    username: String,
    channel: String,
}

impl Supervisor {
    pub fn new(server: String, nickname: String, username: String, channel: String) -> Self {
        Self { server, nickname, username, channel }
    }

    pub async fn run<F>(&self, mut handler: F)
    where
        F: FnMut(IncomingMessage),
    {
        let mut backoff = Backoff::default();

        loop {
            info!("Connecting to DarkIRC");

            match self.connect().await {
                Ok(mut session) => {
                    let connected_at = Instant::now();

                    info!(channel = %self.channel, "IRC session established");

                    loop {
                        match session.next_message().await {
                            Ok(message) => handler(message),
                            Err(err) => {
                                warn!("IRC session ended: {err}");
                                break
                            }
                        }
                    }

                    if connected_at.elapsed() >= STABLE_CONNECTION_TIME {
                        backoff.reset();
                    }
                }

                Err(err) => {
                    warn!("IRC connection failed: {err}");
                }
            }

            let delay = backoff.next_delay();

            info!(seconds = delay.as_secs(), "Waiting to reconnect");

            Timer::after(delay).await;
        }
    }

    async fn connect(&self) -> Result<Session> {
        Session::connect(&self.server, &self.nickname, &self.username, &self.channel).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn increases_retry_delay() {
        let mut backoff = Backoff::default();

        for seconds in [1, 2, 4, 8, 16, 32, 60] {
            assert_eq!(backoff.next_delay(), Duration::from_secs(seconds));
        }
    }

    #[test]
    fn caps_retry_delay() {
        let mut backoff = Backoff::default();

        for _ in 0..20 {
            backoff.next_delay();
        }

        assert_eq!(backoff.next_delay(), MAX_RETRY_DELAY);
        assert_eq!(backoff.next_delay(), MAX_RETRY_DELAY);
    }

    #[test]
    fn resets_retry_delay() {
        let mut backoff = Backoff::default();

        backoff.next_delay();
        backoff.next_delay();
        backoff.reset();

        assert_eq!(backoff.next_delay(), INITIAL_RETRY_DELAY);
    }
}
