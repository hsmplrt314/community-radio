use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::{
    database::{
        Admission, Database, QueueEntry, ResolvedRequest, SkipOutcome, TrackRequest, VoteOutcome,
    },
    source::{SourceError, SourcePolicy},
};

#[derive(Debug, Error)]
pub enum RequestError {
    #[error("{0}")]
    Source(#[from] SourceError),

    #[error("Request storage error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Invalid system timestamp")]
    InvalidTimestamp,
}

pub type Result<T> = std::result::Result<T, RequestError>;

pub struct RequestService {
    database: Database,
    source_policy: SourcePolicy,
    capacity: u32,
    max_outstanding: u32,
}

impl RequestService {
    pub fn new(database: Database, source_policy: SourcePolicy, capacity: u32) -> Self {
        Self {
            database,
            source_policy,
            capacity,
            max_outstanding: crate::database::MAX_OUTSTANDING_REQUESTS,
        }
    }

    pub fn with_max_outstanding(mut self, limit: u32) -> Self {
        self.max_outstanding = limit;
        self
    }

    pub fn max_outstanding(&self) -> u32 {
        self.max_outstanding
    }

    pub fn supported_providers(&self) -> Vec<&'static str> {
        self.source_policy.supported_providers()
    }

    pub fn submit(&mut self, url: &str, requested_by: &str) -> Result<Admission> {
        let source = self.source_policy.validate(url)?;

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| RequestError::InvalidTimestamp)?
            .as_secs();

        let timestamp = i64::try_from(timestamp).map_err(|_| RequestError::InvalidTimestamp)?;

        Ok(self.database.admit_request_with_limit(
            source.as_str(),
            requested_by,
            timestamp,
            self.capacity,
            self.max_outstanding,
        )?)
    }

    pub fn pending_requests(&self, limit: u32) -> Result<Vec<TrackRequest>> {
        Ok(self.database.pending_requests(limit)?)
    }

    pub fn active_requests(&self, limit: u32) -> Result<Vec<TrackRequest>> {
        Ok(self.database.active_requests(limit)?)
    }
}

impl RequestService {
    pub fn vote(&mut self, id: u64, voter: &str) -> Result<VoteOutcome> {
        let Ok(id) = i64::try_from(id) else { return Ok(VoteOutcome::NotFound) };

        Ok(self.database.vote(id, voter)?)
    }

    pub fn ranked_queue(&self, limit: u32) -> Result<Vec<QueueEntry>> {
        Ok(self.database.ranked_queue(limit)?)
    }
}

impl RequestService {
    pub fn current_track(&self) -> Result<Option<ResolvedRequest>> {
        Ok(self.database.current_track()?)
    }

    pub fn skip_vote(&mut self, voter: &str) -> Result<SkipOutcome> {
        Ok(self.database.skip_vote(voter)?)
    }

    pub fn resolved_request(&self, id: i64) -> Result<Option<ResolvedRequest>> {
        Ok(self.database.get_resolved_request(id)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service(capacity: u32) -> RequestService {
        RequestService::new(
            Database::open_in_memory().unwrap(),
            SourcePolicy::new(vec!["example.org".into()]),
            capacity,
        )
    }

    #[test]
    fn accepts_valid_request() {
        let mut service = service(100);

        let result = service.submit("https://example.org/track", "alice").unwrap();

        assert_eq!(result, Admission::Accepted(1));

        let requests = service.pending_requests(10).unwrap();

        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].requested_by, "alice");
        assert_eq!(requests[0].status, "pending");
    }

    #[test]
    fn rejects_invalid_source_without_inserting() {
        let mut service = service(100);

        assert!(matches!(
            service.submit("http://example.org/track", "alice"),
            Err(RequestError::Source(SourceError::UnsupportedScheme))
        ));

        assert!(service.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn rejects_unsupported_provider() {
        let mut service = service(100);

        assert!(matches!(
            service.submit("https://unsupported.org/track", "alice"),
            Err(RequestError::Source(SourceError::UnsupportedProvider))
        ));

        assert!(service.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn stores_normalized_url() {
        let mut service = service(100);

        service.submit("https://EXAMPLE.ORG/Track#section", "alice").unwrap();

        let requests = service.pending_requests(10).unwrap();

        assert_eq!(requests[0].url, "https://example.org/Track");
    }

    #[test]
    fn detects_normalized_duplicate() {
        let mut service = service(100);

        service.submit("https://example.org/track", "alice").unwrap();

        let result = service.submit("https://EXAMPLE.ORG/track#section", "bob").unwrap();

        assert_eq!(result, Admission::Duplicate(1));
        assert_eq!(service.pending_requests(10).unwrap().len(), 1);
    }

    #[test]
    fn enforces_capacity() {
        let mut service = service(1);

        service.submit("https://example.org/first", "alice").unwrap();

        let result = service.submit("https://example.org/second", "bob").unwrap();

        assert_eq!(result, Admission::QueueFull);
    }

    #[test]
    fn propagates_database_error() {
        let mut service = service(100);

        assert!(matches!(
            service.submit("https://example.org/track", ""),
            Err(RequestError::Database(_))
        ));

        assert!(service.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn detects_duplicate_youtube_aliases() {
        let mut service = RequestService::new(
            Database::open_in_memory().unwrap(),
            SourcePolicy::new(vec![
                "www.youtube.com".into(),
                "youtube.com".into(),
                "youtu.be".into(),
            ]),
            100,
        );

        let first = service.submit("https://youtu.be/EEd1tVAJFiU?si=test", "alice").unwrap();

        let second = service.submit("https://www.youtube.com/watch?v=EEd1tVAJFiU", "bob").unwrap();

        assert_eq!(first, Admission::Accepted(1));
        assert_eq!(second, Admission::Duplicate(1));

        let requests = service.pending_requests(10).unwrap();

        assert_eq!(requests.len(), 1);
        assert_eq!(requests[0].url, "https://www.youtube.com/watch?v=EEd1tVAJFiU");
    }
}
