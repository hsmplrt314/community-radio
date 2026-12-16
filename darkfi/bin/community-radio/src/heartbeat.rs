use std::time::{Duration, Instant};

const DEFAULT_INTERVAL: Duration = Duration::from_secs(60);
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, PartialEq, Eq)]
pub enum HeartbeatAction {
    Wait,
    Ping(String),
    Timeout,
}

pub struct Heartbeat {
    interval: Duration,
    timeout: Duration,
    deadline: Instant,
    pending: Option<String>,
    sequence: u64,
}

impl Default for Heartbeat {
    fn default() -> Self {
        Self::new(DEFAULT_INTERVAL, DEFAULT_TIMEOUT)
    }
}

impl Heartbeat {
    pub fn new(interval: Duration, timeout: Duration) -> Self {
        Self { interval, timeout, deadline: Instant::now() + interval, pending: None, sequence: 0 }
    }

    pub fn deadline(&self) -> Instant {
        self.deadline
    }

    pub fn poll(&mut self, now: Instant) -> HeartbeatAction {
        if now < self.deadline {
            return HeartbeatAction::Wait
        }

        if self.pending.is_some() {
            return HeartbeatAction::Timeout
        }

        self.sequence = self.sequence.wrapping_add(1);

        let token = format!("radio-heartbeat-{}", self.sequence);

        self.pending = Some(token.clone());
        self.deadline = now + self.timeout;

        HeartbeatAction::Ping(token)
    }

    pub fn acknowledge(&mut self, token: &str, now: Instant) -> bool {
        if self.pending.as_deref() != Some(token) || now >= self.deadline {
            return false
        }

        self.pending = None;
        self.deadline = now + self.interval;

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const INTERVAL: Duration = Duration::from_secs(60);
    const TIMEOUT: Duration = Duration::from_secs(30);

    #[test]
    fn waits_until_deadline() {
        let mut heartbeat = Heartbeat::new(INTERVAL, TIMEOUT);
        let now = heartbeat.deadline() - Duration::from_secs(1);

        assert_eq!(heartbeat.poll(now), HeartbeatAction::Wait);
    }

    #[test]
    fn generates_ping_at_deadline() {
        let mut heartbeat = Heartbeat::new(INTERVAL, TIMEOUT);
        let now = heartbeat.deadline();

        assert_eq!(heartbeat.poll(now), HeartbeatAction::Ping("radio-heartbeat-1".into()));

        assert_eq!(heartbeat.deadline(), now + TIMEOUT);
    }

    #[test]
    fn accepts_matching_pong() {
        let mut heartbeat = Heartbeat::new(INTERVAL, TIMEOUT);
        let now = heartbeat.deadline();

        heartbeat.poll(now);

        let received_at = now + Duration::from_secs(1);

        assert!(heartbeat.acknowledge("radio-heartbeat-1", received_at));
        assert_eq!(heartbeat.deadline(), received_at + INTERVAL);
    }

    #[test]
    fn rejects_unmatched_pong() {
        let mut heartbeat = Heartbeat::new(INTERVAL, TIMEOUT);
        let now = heartbeat.deadline();

        heartbeat.poll(now);

        assert!(!heartbeat.acknowledge("wrong-token", now));
        assert_eq!(heartbeat.deadline(), now + TIMEOUT);
    }

    #[test]
    fn detects_missing_pong() {
        let mut heartbeat = Heartbeat::new(INTERVAL, TIMEOUT);
        let now = heartbeat.deadline();

        heartbeat.poll(now);

        assert_eq!(heartbeat.poll(now + TIMEOUT), HeartbeatAction::Timeout);
    }

    #[test]
    fn rejects_late_pong() {
        let mut heartbeat = Heartbeat::new(INTERVAL, TIMEOUT);
        let now = heartbeat.deadline();

        heartbeat.poll(now);

        assert!(!heartbeat.acknowledge("radio-heartbeat-1", now + TIMEOUT));
    }

    #[test]
    fn generates_new_token_after_pong() {
        let mut heartbeat = Heartbeat::new(INTERVAL, TIMEOUT);
        let now = heartbeat.deadline();

        heartbeat.poll(now);
        heartbeat.acknowledge("radio-heartbeat-1", now);

        let next = heartbeat.deadline();

        assert_eq!(heartbeat.poll(next), HeartbeatAction::Ping("radio-heartbeat-2".into()));
    }
}
