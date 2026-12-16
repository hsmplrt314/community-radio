use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};

const MAX_USERS: usize = 1024;

pub struct RateLimiter {
    users: HashMap<String, VecDeque<Instant>>,
    limit: usize,
    window: Duration,
}

impl RateLimiter {
    pub fn new(limit: usize, window: Duration) -> Self {
        Self { users: HashMap::new(), limit, window }
    }

    pub fn allow(&mut self, nickname: &str) -> bool {
        self.allow_at(nickname, Instant::now())
    }

    fn allow_at(&mut self, nickname: &str, now: Instant) -> bool {
        let window = self.window;

        self.users.retain(|_, entries| {
            entries.retain(|time| now.saturating_duration_since(*time) < window);

            !entries.is_empty()
        });

        let key = nickname.to_ascii_lowercase();

        if !self.users.contains_key(&key) && self.users.len() >= MAX_USERS {
            return false
        }

        let entries = self.users.entry(key).or_default();

        if entries.len() >= self.limit {
            return false
        }

        entries.push_back(now);

        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enforces_request_limit() {
        let mut limiter = RateLimiter::new(3, Duration::from_secs(300));

        assert!(limiter.allow("alice"));
        assert!(limiter.allow("alice"));
        assert!(limiter.allow("alice"));
        assert!(!limiter.allow("alice"));
    }

    #[test]
    fn separates_users() {
        let mut limiter = RateLimiter::new(1, Duration::from_secs(300));

        assert!(limiter.allow("alice"));
        assert!(limiter.allow("bob"));
        assert!(!limiter.allow("alice"));
    }

    #[test]
    fn compares_nicknames_case_insensitively() {
        let mut limiter = RateLimiter::new(1, Duration::from_secs(300));

        assert!(limiter.allow("alice"));
        assert!(!limiter.allow("ALICE"));
    }

    #[test]
    fn restores_capacity_after_window() {
        let mut limiter = RateLimiter::new(1, Duration::from_secs(300));

        let now = Instant::now();

        assert!(limiter.allow_at("alice", now));

        assert!(!limiter.allow_at("alice", now + Duration::from_secs(299),));

        assert!(limiter.allow_at("alice", now + Duration::from_secs(300),));
    }

    #[test]
    fn bounds_tracked_users() {
        let mut limiter = RateLimiter::new(1, Duration::from_secs(300));

        for id in 0..MAX_USERS {
            assert!(limiter.allow(&format!("user{id}")));
        }

        assert!(!limiter.allow("overflow"));
        assert_eq!(limiter.users.len(), MAX_USERS);
    }
}
