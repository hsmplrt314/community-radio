use std::time::{SystemTime, UNIX_EPOCH};

use thiserror::Error;

use crate::{
    database::{retry_busy, Database},
    redirect::RedirectResolver,
    resolver::{MetadataPolicy, Resolver},
    source::SourcePolicy,
};

#[derive(Debug, Error)]
pub enum WorkerError {
    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Invalid system timestamp")]
    InvalidTimestamp,

    #[error("Unexpected request state: {0}")]
    UnexpectedState(i64),
}

pub type Result<T> = std::result::Result<T, WorkerError>;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Idle,
    Resolved(i64),
    Failed(i64),
}

pub struct ResolutionWorker {
    database: Database,
    resolver: Box<dyn Resolver>,
    source_policy: SourcePolicy,
    metadata_policy: MetadataPolicy,
    redirect_resolver: Option<RedirectResolver>,
}

impl ResolutionWorker {
    pub fn new(
        database: Database,
        resolver: Box<dyn Resolver>,
        source_policy: SourcePolicy,
        metadata_policy: MetadataPolicy,
    ) -> Self {
        Self { database, resolver, source_policy, metadata_policy, redirect_resolver: None }
    }

    pub fn with_redirect_resolver(mut self, resolver: RedirectResolver) -> Self {
        self.redirect_resolver = Some(resolver);
        self
    }

    pub fn process_next(&mut self) -> Result<Outcome> {
        let Some(request) =
            retry_busy("claim_pending_request", || self.database.claim_pending_request())?
        else {
            return Ok(Outcome::Idle)
        };

        let mut source = match self.source_policy.validate(&request.url) {
            Ok(source) => source,
            Err(err) => return self.fail(request.id, &err.to_string()),
        };

        if RedirectResolver::is_share(&source) {
            let Some(resolver) = &self.redirect_resolver else {
                return self.fail(request.id, "SoundCloud share links are not enabled")
            };

            source = match resolver.resolve(&source, &self.source_policy) {
                Ok(source) => source,
                Err(err) => return self.fail(request.id, &err.to_string()),
            };

            let accepted = retry_busy("canonicalize_resolving_request", || {
                self.database.canonicalize_resolving_request(request.id, source.as_str())
            })?;

            if !accepted {
                return Ok(Outcome::Failed(request.id))
            }
        }

        let metadata = match self.resolver.resolve(&source) {
            Ok(metadata) => metadata,
            Err(err) => return self.fail(request.id, &err.to_string()),
        };

        if let Err(err) = self.metadata_policy.validate(&metadata) {
            return self.fail(request.id, &err.to_string())
        }

        let timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|_| WorkerError::InvalidTimestamp)?
            .as_secs();

        let timestamp = i64::try_from(timestamp).map_err(|_| WorkerError::InvalidTimestamp)?;

        let completed = retry_busy("complete_resolution", || {
            self.database.complete_resolution(request.id, &metadata, timestamp)
        })?;

        if !completed {
            return Err(WorkerError::UnexpectedState(request.id))
        }

        Ok(Outcome::Resolved(request.id))
    }

    fn fail(&self, id: i64, reason: &str) -> Result<Outcome> {
        let failed = retry_busy("fail_resolution", || self.database.fail_resolution(id, reason))?;

        if !failed {
            return Err(WorkerError::UnexpectedState(id))
        }

        Ok(Outcome::Failed(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{
        resolver::{ResolveError, TrackMetadata, DEFAULT_MAX_DURATION},
        source::SourceUrl,
    };

    struct TestResolver {
        duration: u64,
    }

    impl Resolver for TestResolver {
        fn resolve(&self, source: &SourceUrl) -> crate::resolver::Result<TrackMetadata> {
            if source.as_str() == "https://example.org/missing" {
                return Err(ResolveError::Unavailable)
            }

            TrackMetadata::new(
                "test".into(),
                "track-1".into(),
                "Example Track".into(),
                Some("Example Artist".into()),
                self.duration,
            )
        }
    }

    fn worker(duration: u64) -> ResolutionWorker {
        ResolutionWorker::new(
            Database::open_in_memory().unwrap(),
            Box::new(TestResolver { duration }),
            SourcePolicy::new(vec!["example.org".into()]),
            MetadataPolicy::default(),
        )
    }

    #[test]
    fn reports_idle_when_queue_is_empty() {
        let mut worker = worker(240);

        assert_eq!(worker.process_next().unwrap(), Outcome::Idle);
    }

    #[test]
    fn resolves_pending_request() {
        let mut worker = worker(240);

        let id =
            worker.database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Resolved(id));

        let request = worker.database.get_request(id).unwrap().unwrap();

        assert_eq!(request.status, "resolved");
    }

    #[test]
    fn persists_resolved_metadata() {
        let mut worker = worker(240);

        let id =
            worker.database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        worker.process_next().unwrap();

        let resolved = worker.database.get_resolved_request(id).unwrap().unwrap();

        assert_eq!(resolved.metadata.provider(), "test");
        assert_eq!(resolved.metadata.source_id(), "track-1");
        assert_eq!(resolved.metadata.title(), "Example Track");
        assert_eq!(resolved.metadata.artist(), Some("Example Artist"));
        assert_eq!(resolved.metadata.duration(), 240);
        assert!(resolved.resolved_at >= 1000);
    }

    #[test]
    fn processes_requests_in_order() {
        let mut worker = worker(240);

        let first =
            worker.database.insert_request("https://example.org/first", "alice", 1000).unwrap();

        let second =
            worker.database.insert_request("https://example.org/second", "bob", 1001).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Resolved(first));
        assert_eq!(worker.process_next().unwrap(), Outcome::Resolved(second));
        assert_eq!(worker.process_next().unwrap(), Outcome::Idle);
    }

    #[test]
    fn records_resolution_failure() {
        let mut worker = worker(240);

        let id =
            worker.database.insert_request("https://example.org/missing", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Failed(id));

        let request = worker.database.get_request(id).unwrap().unwrap();

        assert_eq!(request.status, "failed");
        assert!(worker.database.get_resolved_request(id).unwrap().is_none());
    }

    #[test]
    fn rejects_unsupported_source() {
        let mut worker = worker(240);

        let id =
            worker.database.insert_request("https://unsupported.org/track", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Failed(id));

        let request = worker.database.get_request(id).unwrap().unwrap();

        assert_eq!(request.status, "failed");
    }

    #[test]
    fn rejects_invalid_source() {
        let mut worker = worker(240);

        let id = worker.database.insert_request("http://example.org/track", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Failed(id));
    }

    #[test]
    fn accepts_maximum_duration() {
        let mut worker = worker(DEFAULT_MAX_DURATION);

        let id =
            worker.database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Resolved(id));

        let resolved = worker.database.get_resolved_request(id).unwrap().unwrap();

        assert_eq!(resolved.metadata.duration(), 7200);
    }

    #[test]
    fn rejects_duration_above_limit() {
        let mut worker = worker(DEFAULT_MAX_DURATION + 1);

        let id =
            worker.database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Failed(id));
        assert!(worker.database.get_resolved_request(id).unwrap().is_none());
    }

    #[test]
    fn continues_after_resolution_failure() {
        let mut worker = worker(240);

        let first =
            worker.database.insert_request("https://example.org/missing", "alice", 1000).unwrap();

        let second =
            worker.database.insert_request("https://example.org/track", "bob", 1001).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Failed(first));
        assert_eq!(worker.process_next().unwrap(), Outcome::Resolved(second));
        assert_eq!(worker.process_next().unwrap(), Outcome::Idle);
    }

    #[test]
    fn does_not_process_resolved_request_again() {
        let mut worker = worker(240);

        let id =
            worker.database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Resolved(id));
        assert_eq!(worker.process_next().unwrap(), Outcome::Idle);
    }

    #[test]
    fn does_not_process_failed_request_again() {
        let mut worker = worker(240);

        let id =
            worker.database.insert_request("https://example.org/missing", "alice", 1000).unwrap();

        assert_eq!(worker.process_next().unwrap(), Outcome::Failed(id));
        assert_eq!(worker.process_next().unwrap(), Outcome::Idle);
    }
}
