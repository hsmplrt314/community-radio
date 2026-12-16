use thiserror::Error;
use tracing::{info, warn};

use crate::{
    cache::{AudioCache, CacheError},
    database::Database,
    prepare::{AudioPreparer, PREPARATION_RESERVE},
    source::SourcePolicy,
};

const PREFETCH_LIMIT: u32 = 50;

#[derive(Debug, Error)]
pub enum PreparationWorkerError {
    #[error("Database error: {0}")]
    Database(#[from] rusqlite::Error),

    #[error("Cache error: {0}")]
    Cache(#[from] CacheError),

    #[error("Unexpected request state: {0}")]
    UnexpectedState(i64),
}

pub type Result<T> = std::result::Result<T, PreparationWorkerError>;

#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Idle,
    Ready(i64),
    Failed(i64),
}

pub struct PreparationWorker {
    database: Database,
    cache: AudioCache,
    preparer: AudioPreparer,
    source_policy: SourcePolicy,
    prefetch_limit: u32,
}

impl PreparationWorker {
    pub fn new(
        database: Database,
        cache: AudioCache,
        preparer: AudioPreparer,
        source_policy: SourcePolicy,
    ) -> Self {
        Self { database, cache, preparer, source_policy, prefetch_limit: PREFETCH_LIMIT }
    }

    pub fn with_prefetch_limit(mut self, limit: u32) -> Self {
        self.prefetch_limit = limit;
        self
    }

    pub fn process_next(&self) -> Result<Outcome> {
        if self.database.ready_count()? >= self.prefetch_limit {
            return Ok(Outcome::Idle)
        }

        let Some(request) = self.database.next_resolved_request()? else {
            return Ok(Outcome::Idle)
        };

        let id = request.id;

        let resolved = self
            .database
            .get_resolved_request(id)?
            .ok_or(PreparationWorkerError::UnexpectedState(id))?;

        let source = match self.source_policy.validate(&request.url) {
            Ok(source) => source,
            Err(err) => return self.fail(id, &err.to_string()),
        };

        if let Some(cache_id) = self.database.recording_cache_id(id)? {
            if self.cache.contains(cache_id)? {
                if !self.database.reuse_cached_preparation(id, cache_id)? {
                    return Ok(Outcome::Idle)
                }

                info!(request_id = id, cache_id, "Reusing cached recording");

                return Ok(Outcome::Ready(id))
            }

            self.database.invalidate_recording_cache(id)?;
        }

        if self.cache.available_bytes()? < PREPARATION_RESERVE {
            return Ok(Outcome::Idle)
        }

        info!(request_id = id, "Preparing audio");

        match self.preparer.prepare(&self.cache, id, &source, &resolved.metadata) {
            Ok(prepared) => {
                if !self.database.complete_cached_preparation(id, id)? {
                    return Err(PreparationWorkerError::UnexpectedState(id))
                }

                info!(
                    request_id = id,
                    size = prepared.metadata.size,
                    duration = prepared.metadata.duration,
                    "Track ready"
                );

                Ok(Outcome::Ready(id))
            }

            Err(err) => self.fail(id, &err.to_string()),
        }
    }

    fn fail(&self, id: i64, reason: &str) -> Result<Outcome> {
        warn!(request_id = id, "Audio preparation failed: {reason}");

        if !self.database.fail_preparation(id, reason)? {
            return Err(PreparationWorkerError::UnexpectedState(id))
        }

        Ok(Outcome::Failed(id))
    }
}
