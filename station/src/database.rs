use std::{path::Path, time::Duration};

use rusqlite::{params, Connection, TransactionBehavior};

use crate::{resolver::TrackMetadata, schema};

pub type Result<T> = rusqlite::Result<T>;
pub const MAX_OUTSTANDING_REQUESTS: u32 = 5;

const MEDIA_RETRY_DELAYS_MS: [u64; 3] = [100, 250, 500];

pub(crate) fn retry_busy<T>(
    operation: &'static str,
    mut action: impl FnMut() -> Result<T>,
) -> Result<T> {
    for (attempt, delay) in MEDIA_RETRY_DELAYS_MS.into_iter().enumerate() {
        match action() {
            Err(err) if err.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy) => {
                tracing::warn!(
                    operation,
                    retry = attempt + 1,
                    delay_ms = delay,
                    "Media database busy"
                );

                std::thread::sleep(Duration::from_millis(delay));
            }

            result => return result,
        }
    }

    let result = action();

    if let Err(err) = &result {
        tracing::error!(
            operation,
            error = %err,
            "Media database operation failed after retries"
        );
    }

    result
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrackRequest {
    pub id: i64,
    pub url: String,
    pub requested_by: String,
    pub requested_at: i64,
    pub status: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LibraryRecording {
    pub request_id: i64,
    pub recording_id: i64,
    pub cache_id: i64,
    pub shuffle_cycle: i64,
    pub last_played: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Admission {
    Accepted(i64),
    Duplicate(i64),
    QueueFull,
    UserLimitReached,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedRequest {
    pub request_id: i64,
    pub metadata: TrackMetadata,
    pub resolved_at: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum VoteOutcome {
    Accepted(u32),
    Duplicate(u32),
    NotFound,
    NotEligible,
    InvalidVoter,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueueEntry {
    pub request: TrackRequest,
    pub votes: u32,
}

pub struct Database {
    connection: Connection,
}

impl Database {
    pub fn open(path: &Path) -> Result<Self> {
        Self::initialize(Connection::open(path)?)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::initialize(Connection::open_in_memory()?)
    }

    fn initialize(mut connection: Connection) -> Result<Self> {
        connection.busy_timeout(Duration::from_secs(5))?;
        connection.pragma_update(None, "foreign_keys", true)?;

        schema::initialize(&mut connection)?;

        Ok(Self { connection })
    }

    pub fn insert_request(&self, url: &str, requested_by: &str, requested_at: i64) -> Result<i64> {
        self.connection.execute(
            "INSERT INTO requests (url, requested_by, requested_at)
             VALUES (?1, ?2, ?3)",
            params![url, requested_by, requested_at],
        )?;

        Ok(self.connection.last_insert_rowid())
    }

    pub fn admit_request(
        &mut self,
        url: &str,
        requested_by: &str,
        requested_at: i64,
        capacity: u32,
    ) -> Result<Admission> {
        self.admit_request_with_limit(
            url,
            requested_by,
            requested_at,
            capacity,
            MAX_OUTSTANDING_REQUESTS,
        )
    }

    pub fn admit_request_with_limit(
        &mut self,
        url: &str,
        requested_by: &str,
        requested_at: i64,
        capacity: u32,
        max_outstanding: u32,
    ) -> Result<Admission> {
        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let duplicate = {
            let mut statement = transaction.prepare(
                "SELECT id FROM requests
                 WHERE url = ?1
                 AND status IN ('pending', 'resolving', 'resolved', 'ready', 'playing')
                 ORDER BY id ASC
                 LIMIT 1",
            )?;

            let mut rows = statement.query(params![url])?;

            match rows.next()? {
                Some(row) => Some(row.get::<_, i64>(0)?),
                None => None,
            }
        };

        if let Some(id) = duplicate {
            transaction.commit()?;

            return Ok(Admission::Duplicate(id))
        }

        let count: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM requests
             WHERE status IN ('pending', 'resolving', 'resolved', 'ready', 'playing')",
            [],
            |row| row.get(0),
        )?;

        if count >= i64::from(capacity) {
            transaction.commit()?;

            return Ok(Admission::QueueFull)
        }

        let outstanding: i64 = transaction.query_row(
            "SELECT COUNT(*) FROM requests
             WHERE requested_by = ?1 COLLATE NOCASE
             AND status IN ('pending', 'resolving', 'resolved', 'ready')",
            params![requested_by],
            |row| row.get(0),
        )?;

        if outstanding >= i64::from(max_outstanding) {
            transaction.commit()?;

            return Ok(Admission::UserLimitReached)
        }

        transaction.execute(
            "INSERT INTO requests (url, requested_by, requested_at)
             VALUES (?1, ?2, ?3)",
            params![url, requested_by, requested_at],
        )?;

        let id = transaction.last_insert_rowid();

        transaction.commit()?;

        Ok(Admission::Accepted(id))
    }

    pub fn get_request(&self, id: i64) -> Result<Option<TrackRequest>> {
        let mut statement = self.connection.prepare(
            "SELECT id, url, requested_by, requested_at, status
             FROM requests
             WHERE id = ?1",
        )?;

        let mut rows = statement.query(params![id])?;

        match rows.next()? {
            Some(row) => Ok(Some(Self::read_request(row)?)),
            None => Ok(None),
        }
    }

    pub fn pending_requests(&self, limit: u32) -> Result<Vec<TrackRequest>> {
        let mut statement = self.connection.prepare(
            "SELECT id, url, requested_by, requested_at, status
             FROM requests
             WHERE status = 'pending'
             ORDER BY id ASC
             LIMIT ?1",
        )?;

        let rows = statement.query_map(params![limit], Self::read_request)?;

        rows.collect()
    }

    pub fn claim_pending_request(&mut self) -> Result<Option<TrackRequest>> {
        let pending: bool = self.connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM requests WHERE status = 'pending'
            )",
            [],
            |row| row.get(0),
        )?;

        if !pending {
            return Ok(None)
        }

        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let request = {
            let mut statement = transaction.prepare(
                "SELECT id, url, requested_by, requested_at, status
                 FROM requests
                 WHERE status = 'pending'
                 ORDER BY (
                     SELECT COUNT(*) FROM votes
                     WHERE request_id = requests.id
                 ) DESC, id ASC
                 LIMIT 1",
            )?;

            let mut rows = statement.query([])?;

            match rows.next()? {
                Some(row) => Some(Self::read_request(row)?),
                None => None,
            }
        };

        let Some(mut request) = request else {
            transaction.commit()?;

            return Ok(None)
        };

        transaction.execute(
            "UPDATE requests
             SET status = 'resolving'
             WHERE id = ?1 AND status = 'pending'",
            params![request.id],
        )?;

        transaction.commit()?;

        request.status = "resolving".into();

        Ok(Some(request))
    }

    pub fn canonicalize_resolving_request(&mut self, id: i64, url: &str) -> Result<bool> {
        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let duplicate: bool = transaction.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM requests
                WHERE id != ?1
                  AND url = ?2
                  AND status IN (
                      'pending', 'resolving', 'resolved', 'ready', 'playing'
                  )
            )",
            params![id, url],
            |row| row.get(0),
        )?;

        let changed = if duplicate {
            transaction.execute(
                "UPDATE requests
                 SET url = ?2,
                     status = 'failed',
                     failure_reason = 'Track already requested'
                 WHERE id = ?1 AND status = 'resolving'",
                params![id, url],
            )?
        } else {
            transaction.execute(
                "UPDATE requests
                 SET url = ?2
                 WHERE id = ?1 AND status = 'resolving'",
                params![id, url],
            )?
        };

        if changed != 1 {
            return Err(rusqlite::Error::InvalidQuery)
        }

        transaction.commit()?;

        Ok(!duplicate)
    }

    pub fn complete_resolution(
        &self,
        id: i64,
        metadata: &TrackMetadata,
        resolved_at: i64,
    ) -> Result<bool> {
        let duration =
            i64::try_from(metadata.duration()).map_err(|_| rusqlite::Error::InvalidQuery)?;

        let transaction = self.connection.unchecked_transaction()?;

        transaction.execute(
            "INSERT INTO recordings (provider, source_id)
             VALUES (?1, ?2)
             ON CONFLICT(provider, source_id) DO NOTHING",
            params![metadata.provider(), metadata.source_id()],
        )?;

        let recording_id: i64 = transaction.query_row(
            "SELECT id FROM recordings
             WHERE provider = ?1 AND source_id = ?2",
            params![metadata.provider(), metadata.source_id()],
            |row| row.get(0),
        )?;

        let changed = transaction.execute(
            "UPDATE requests
             SET status = 'resolved',
                 provider = ?2,
                 source_id = ?3,
                 title = ?4,
                 artist = ?5,
                 duration = ?6,
                 resolved_at = ?7,
                 recording_id = ?8,
                 failure_reason = NULL
             WHERE id = ?1 AND status = 'resolving'",
            params![
                id,
                metadata.provider(),
                metadata.source_id(),
                metadata.title(),
                metadata.artist(),
                duration,
                resolved_at,
                recording_id,
            ],
        )?;

        if changed != 1 {
            return Ok(false)
        }

        transaction.commit()?;

        Ok(true)
    }

    pub fn recording_id(&self, request_id: i64) -> Result<Option<i64>> {
        self.connection.query_row(
            "SELECT recording_id FROM requests WHERE id = ?1",
            params![request_id],
            |row| row.get(0),
        )
    }

    pub fn recording_cache_id(&self, request_id: i64) -> Result<Option<i64>> {
        self.connection.query_row(
            "SELECT recordings.cache_id
             FROM requests
             JOIN recordings ON recordings.id = requests.recording_id
             WHERE requests.id = ?1",
            params![request_id],
            |row| row.get(0),
        )
    }

    pub fn set_recording_cache(&self, request_id: i64, cache_id: i64) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE recordings
             SET cache_id = ?2,
                 cache_initialized = 1
             WHERE id = (
                 SELECT recording_id FROM requests WHERE id = ?1
             )",
            params![request_id, cache_id],
        )?;

        Ok(changed == 1)
    }

    pub fn record_playback(&self, request_id: i64) -> Result<()> {
        self.connection.execute(
            "UPDATE recordings
             SET last_played = (
                 SELECT COALESCE(MAX(last_played), 0) + 1
                 FROM recordings
             ),
             shuffle_cycle = (
                 SELECT cycle FROM shuffle_state WHERE id = 1
             )
             WHERE id = (
                 SELECT recording_id
                 FROM requests WHERE id = ?1
             )",
            params![request_id],
        )?;

        Ok(())
    }

    pub fn advance_shuffle_cycle(&self) -> Result<()> {
        self.connection.execute(
            "UPDATE shuffle_state
             SET cycle = cycle + 1
             WHERE id = 1",
            [],
        )?;

        Ok(())
    }

    pub fn recording_last_played(&self, request_id: i64) -> Result<i64> {
        self.connection.query_row(
            "SELECT recordings.last_played
             FROM requests
             JOIN recordings
                 ON recordings.id = requests.recording_id
             WHERE requests.id = ?1",
            params![request_id],
            |row| row.get(0),
        )
    }

    pub fn recording_cache_initialized(&self, request_id: i64) -> Result<bool> {
        self.connection.query_row(
            "SELECT recordings.cache_initialized
             FROM recordings
             JOIN requests
                 ON requests.recording_id = recordings.id
             WHERE requests.id = ?1",
            params![request_id],
            |row| row.get(0),
        )
    }

    pub fn recording_shuffle_cycle(&self, request_id: i64) -> Result<i64> {
        self.connection.query_row(
            "SELECT recordings.shuffle_cycle
             FROM recordings
             JOIN requests
                 ON requests.recording_id = recordings.id
             WHERE requests.id = ?1",
            params![request_id],
            |row| row.get(0),
        )
    }

    pub fn current_shuffle_cycle(&self) -> Result<i64> {
        self.connection
            .query_row("SELECT cycle FROM shuffle_state WHERE id = 1", [], |row| row.get(0))
    }

    pub fn complete_cached_preparation(&self, request_id: i64, cache_id: i64) -> Result<bool> {
        let transaction = self.connection.unchecked_transaction()?;

        let changed = transaction.execute(
            "UPDATE recordings
             SET cache_id = ?2,
                cache_initialized = 1
             WHERE id = (
                 SELECT recording_id FROM requests
                 WHERE id = ?1 AND status = 'resolved'
             )
             AND (cache_id IS NULL OR cache_id = ?2)",
            params![request_id, cache_id],
        )?;

        if changed != 1 {
            return Ok(false)
        }

        let changed = transaction.execute(
            "UPDATE requests
             SET status = 'ready',
                 failure_reason = NULL
             WHERE id = ?1 AND status = 'resolved'",
            params![request_id],
        )?;

        if changed != 1 {
            return Ok(false)
        }

        transaction.commit()?;

        Ok(true)
    }

    pub fn reuse_cached_preparation(&self, request_id: i64, cache_id: i64) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE requests
             SET status = 'ready',
                 failure_reason = NULL
             WHERE id = ?1
             AND status = 'resolved'
             AND EXISTS (
                 SELECT 1 FROM recordings
                 WHERE recordings.id = requests.recording_id
                 AND recordings.cache_id = ?2
             )",
            params![request_id, cache_id],
        )?;

        Ok(changed == 1)
    }

    pub fn clear_recording_cache(&self, request_id: i64, cache_id: i64) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE recordings
             SET cache_id = NULL,
                cache_initialized = 1
             WHERE id = (
                 SELECT recording_id FROM requests
                 WHERE id = ?1
             )
             AND cache_id = ?2
             AND NOT EXISTS (
                 SELECT 1 FROM requests AS active
                 WHERE active.recording_id = recordings.id
                 AND active.status IN (
                     'resolved', 'ready', 'playing'
                 )
             )",
            params![request_id, cache_id],
        )?;

        Ok(changed == 1)
    }

    pub fn evict_recording(
        &self,
        request_id: i64,
        cache_id: i64,
        cache: &crate::cache::AudioCache,
    ) -> std::result::Result<bool, Box<dyn std::error::Error>> {
        let transaction = self.connection.unchecked_transaction()?;

        let changed = transaction.execute(
            "UPDATE recordings
             SET cache_id = NULL,
                 cache_initialized = 1
             WHERE id = (
                 SELECT recording_id FROM requests WHERE id = ?1
             )
             AND cache_id = ?2
             AND NOT EXISTS (
                 SELECT 1 FROM requests AS active
                 WHERE active.recording_id = recordings.id
                 AND active.status IN (
                     'resolved', 'ready', 'playing'
                 )
             )",
            params![request_id, cache_id],
        )?;

        if changed != 1 {
            return Ok(false)
        }

        Self::clear_recording_votes(&transaction, request_id)?;

        cache.remove(cache_id)?;

        transaction.commit()?;

        Ok(true)
    }

    pub(crate) fn resolved_request_ids(&self) -> Result<Vec<i64>> {
        let mut statement = self.connection.prepare(
            "SELECT id FROM requests
             WHERE status = 'resolved'
             ORDER BY id",
        )?;

        let rows = statement.query_map([], |row| row.get(0))?;

        rows.collect()
    }

    pub(crate) fn cached_recording_references(&self) -> Result<Vec<(i64, i64)>> {
        let mut statement = self.connection.prepare(
            "SELECT MAX(requests.id), recordings.cache_id
             FROM recordings
             JOIN requests ON requests.recording_id = recordings.id
             WHERE recordings.cache_id IS NOT NULL
             GROUP BY recordings.id, recordings.cache_id",
        )?;

        let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;

        rows.collect()
    }

    pub fn cached_recording_candidates(&self) -> Result<Vec<i64>> {
        let mut statement = self.connection.prepare(
            "SELECT id FROM requests
             WHERE recording_id IS NOT NULL
             AND status IN (
                 'resolved', 'ready', 'playing', 'played', 'skipped'
             )
             ORDER BY id DESC",
        )?;

        let rows = statement.query_map([], |row| row.get(0))?;

        rows.collect()
    }

    pub fn invalidate_recording_cache(&self, request_id: i64) -> Result<()> {
        let transaction = self.connection.unchecked_transaction()?;

        transaction.execute(
            "UPDATE recordings
             SET cache_id = NULL,
                cache_initialized = 1
             WHERE id = (
                 SELECT recording_id FROM requests WHERE id = ?1
             )",
            params![request_id],
        )?;

        transaction.execute(
            "UPDATE requests
             SET status = 'resolved'
             WHERE recording_id = (
                 SELECT recording_id FROM requests WHERE id = ?1
             )
             AND status = 'ready'",
            params![request_id],
        )?;

        Self::clear_recording_votes(&transaction, request_id)?;

        transaction.commit()?;

        Ok(())
    }

    pub fn invalidate_cached_audio(
        &self,
        request_id: i64,
        cache: &crate::cache::AudioCache,
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let transaction = self.connection.unchecked_transaction()?;

        transaction.execute(
            "UPDATE recordings
             SET cache_initialized = 1
             WHERE id = (
                 SELECT recording_id FROM requests WHERE id = ?1
             )",
            params![request_id],
        )?;

        let cache_id: Option<i64> = transaction.query_row(
            "SELECT recordings.cache_id
             FROM recordings
             JOIN requests ON requests.recording_id = recordings.id
             WHERE requests.id = ?1",
            params![request_id],
            |row| row.get(0),
        )?;

        transaction.execute(
            "UPDATE recordings
             SET cache_id = NULL
             WHERE id = (
                 SELECT recording_id FROM requests WHERE id = ?1
             )",
            params![request_id],
        )?;

        transaction.execute(
            "UPDATE requests
             SET status = 'resolved'
             WHERE recording_id = (
                 SELECT recording_id FROM requests WHERE id = ?1
             )
             AND status = 'ready'",
            params![request_id],
        )?;

        Self::clear_recording_votes(&transaction, request_id)?;

        if let Some(cache_id) = cache_id {
            cache.remove(cache_id)?;
        }

        transaction.commit()?;

        Ok(())
    }

    pub fn fail_resolution(&self, id: i64, reason: &str) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE requests
             SET status = 'failed',
                 failure_reason = ?2
             WHERE id = ?1 AND status = 'resolving'",
            params![id, reason],
        )?;

        Ok(changed == 1)
    }

    pub fn recover_interrupted_resolutions(&self) -> Result<usize> {
        self.connection.execute(
            "UPDATE requests
             SET status = 'pending'
             WHERE status = 'resolving'",
            [],
        )
    }

    pub fn get_resolved_request(&self, id: i64) -> Result<Option<ResolvedRequest>> {
        let mut statement = self.connection.prepare(
            "SELECT provider, source_id, title, artist, duration, resolved_at
             FROM requests
             WHERE id = ?1 AND resolved_at IS NOT NULL",
        )?;

        let mut rows = statement.query(params![id])?;

        let Some(row) = rows.next()? else { return Ok(None) };

        let duration: i64 = row.get(4)?;
        let duration = u64::try_from(duration).map_err(|_| rusqlite::Error::InvalidQuery)?;

        let metadata =
            TrackMetadata::new(row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, duration)
                .map_err(|_| rusqlite::Error::InvalidQuery)?;

        Ok(Some(ResolvedRequest { request_id: id, metadata, resolved_at: row.get(5)? }))
    }

    fn read_request(row: &rusqlite::Row<'_>) -> Result<TrackRequest> {
        Ok(TrackRequest {
            id: row.get(0)?,
            url: row.get(1)?,
            requested_by: row.get(2)?,
            requested_at: row.get(3)?,
            status: row.get(4)?,
        })
    }
}

impl Database {
    pub fn next_resolved_request(&self) -> Result<Option<TrackRequest>> {
        let mut statement = self.connection.prepare(
            "SELECT id, url, requested_by, requested_at, status
             FROM requests
             WHERE status = 'resolved'
             ORDER BY (
                 SELECT COUNT(*) FROM votes
                 WHERE request_id = requests.id
             ) DESC, id ASC
             LIMIT 1",
        )?;

        let mut rows = statement.query([])?;

        match rows.next()? {
            Some(row) => Ok(Some(Self::read_request(row)?)),
            None => Ok(None),
        }
    }

    pub fn ready_count(&self) -> Result<u32> {
        self.connection.query_row(
            "SELECT COUNT(*) FROM requests
             WHERE status = 'ready'",
            [],
            |row| row.get(0),
        )
    }

    pub fn complete_preparation(&self, id: i64) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE requests
             SET status = 'ready',
                 failure_reason = NULL
             WHERE id = ?1 AND status = 'resolved'",
            params![id],
        )?;

        Ok(changed == 1)
    }

    pub fn fail_preparation(&self, id: i64, reason: &str) -> Result<bool> {
        let changed = self.connection.execute(
            "UPDATE requests
             SET status = 'failed',
                 failure_reason = ?2
             WHERE id = ?1 AND status = 'resolved'",
            params![id, reason],
        )?;

        Ok(changed == 1)
    }

    pub fn active_requests(&self, limit: u32) -> Result<Vec<TrackRequest>> {
        let mut statement = self.connection.prepare(
            "SELECT id, url, requested_by, requested_at, status
             FROM requests
             WHERE status IN (
                 'pending', 'resolving', 'resolved', 'ready', 'playing'
             )
             ORDER BY id ASC
             LIMIT ?1",
        )?;

        let rows = statement.query_map(params![limit], Self::read_request)?;

        rows.collect()
    }
}

impl Database {
    pub fn vote(&mut self, id: i64, voter: &str) -> Result<VoteOutcome> {
        if voter.is_empty() || voter.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Ok(VoteOutcome::InvalidVoter)
        }

        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let status = {
            let mut statement = transaction.prepare("SELECT status FROM requests WHERE id = ?1")?;

            let mut rows = statement.query(params![id])?;

            match rows.next()? {
                Some(row) => Some(row.get::<_, String>(0)?),
                None => None,
            }
        };

        let Some(status) = status else { return Ok(VoteOutcome::NotFound) };

        if matches!(status.as_str(), "played" | "skipped") {
            let recording_id: Option<i64> = transaction.query_row(
                "SELECT recording_id FROM requests
                 WHERE id = ?1",
                params![id],
                |row| row.get(0),
            )?;

            let Some(recording_id) = recording_id else { return Ok(VoteOutcome::NotEligible) };

            let eligible: bool = transaction.query_row(
                "SELECT EXISTS (
                    SELECT 1 FROM recordings
                    WHERE id = ?1
                    AND cache_id IS NOT NULL
                    AND NOT EXISTS (
                        SELECT 1 FROM requests
                        WHERE recording_id = ?1
                        AND status IN (
                            'pending', 'resolving',
                            'resolved', 'ready', 'playing'
                        )
                    )
                )",
                params![recording_id],
                |row| row.get(0),
            )?;

            if !eligible {
                return Ok(VoteOutcome::NotEligible)
            }

            let changed = transaction.execute(
                "INSERT INTO recording_votes (recording_id, voter)
                 VALUES (?1, ?2)
                 ON CONFLICT(recording_id, voter) DO NOTHING",
                params![recording_id, voter.to_ascii_lowercase()],
            )?;

            let count: u32 = transaction.query_row(
                "SELECT COUNT(*) FROM recording_votes
                 WHERE recording_id = ?1",
                params![recording_id],
                |row| row.get(0),
            )?;

            transaction.commit()?;

            return if changed == 0 {
                Ok(VoteOutcome::Duplicate(count))
            } else {
                Ok(VoteOutcome::Accepted(count))
            }
        }

        if !matches!(status.as_str(), "pending" | "resolving" | "resolved" | "ready") {
            return Ok(VoteOutcome::NotEligible)
        }

        let changed = transaction.execute(
            "INSERT INTO votes (request_id, voter)
             VALUES (?1, ?2)
             ON CONFLICT(request_id, voter) DO NOTHING",
            params![id, voter.to_ascii_lowercase()],
        )?;

        let count: u32 = transaction.query_row(
            "SELECT COUNT(*) FROM votes WHERE request_id = ?1",
            params![id],
            |row| row.get(0),
        )?;

        transaction.commit()?;

        if changed == 0 {
            Ok(VoteOutcome::Duplicate(count))
        } else {
            Ok(VoteOutcome::Accepted(count))
        }
    }

    pub fn vote_count(&self, id: i64) -> Result<u32> {
        self.connection.query_row(
            "SELECT COUNT(*) FROM votes WHERE request_id = ?1",
            params![id],
            |row| row.get(0),
        )
    }

    pub fn recording_vote_count(&self, request_id: i64) -> Result<u32> {
        self.connection.query_row(
            "SELECT COUNT(*) FROM recording_votes
             WHERE recording_id = (
                 SELECT recording_id FROM requests
                 WHERE id = ?1
             )",
            params![request_id],
            |row| row.get(0),
        )
    }

    fn clear_recording_votes(connection: &Connection, request_id: i64) -> Result<()> {
        connection.execute(
            "DELETE FROM recording_votes
             WHERE recording_id = (
                 SELECT recording_id FROM requests
                 WHERE id = ?1
             )",
            params![request_id],
        )?;

        Ok(())
    }

    pub fn ranked_queue(&self, limit: u32) -> Result<Vec<QueueEntry>> {
        let mut statement = self.connection.prepare(
            "SELECT id, url, requested_by, requested_at, status,
                    (SELECT COUNT(*) FROM votes
                     WHERE request_id = requests.id) AS vote_count
             FROM requests
             WHERE status IN ('pending', 'resolving', 'resolved', 'ready')
             ORDER BY vote_count DESC, id ASC
             LIMIT ?1",
        )?;

        let rows = statement.query_map(params![limit], |row| {
            Ok(QueueEntry { request: Self::read_request(row)?, votes: row.get(5)? })
        })?;

        rows.collect()
    }

    pub fn next_ready_request(&self) -> Result<Option<TrackRequest>> {
        let mut statement = self.connection.prepare(
            "SELECT id, url, requested_by, requested_at, status
             FROM requests
             WHERE status = 'ready'
             ORDER BY (
                 SELECT COUNT(*) FROM votes
                 WHERE request_id = requests.id
             ) DESC, id ASC
             LIMIT 1",
        )?;

        let mut rows = statement.query([])?;

        match rows.next()? {
            Some(row) => Ok(Some(Self::read_request(row)?)),
            None => Ok(None),
        }
    }

    pub fn library_recordings(&self) -> Result<Vec<LibraryRecording>> {
        let mut statement = self.connection.prepare(
            "SELECT
                 MAX(requests.id),
                 recordings.id,
                 recordings.cache_id,
                 recordings.shuffle_cycle,
                 recordings.last_played
             FROM recordings
             JOIN requests
                 ON requests.recording_id = recordings.id
             WHERE requests.status IN ('played', 'skipped')
               AND requests.resolved_at IS NOT NULL
               AND recordings.cache_id IS NOT NULL
             GROUP BY recordings.id
             ORDER BY MAX(requests.id) DESC",
        )?;

        let rows = statement.query_map([], |row| {
            Ok(LibraryRecording {
                request_id: row.get(0)?,
                recording_id: row.get(1)?,
                cache_id: row.get(2)?,
                shuffle_cycle: row.get(3)?,
                last_played: row.get(4)?,
            })
        })?;

        rows.collect()
    }

    pub fn library_candidates(&self) -> Result<Vec<TrackRequest>> {
        let mut statement = self.connection.prepare(
            "SELECT id, url, requested_by, requested_at, status
             FROM requests
             WHERE status IN ('played', 'skipped')
             AND resolved_at IS NOT NULL
             ORDER BY id DESC",
        )?;

        let rows = statement.query_map([], Self::read_request)?;

        rows.collect()
    }

    pub fn claim_library_track(&mut self, id: i64) -> Result<bool> {
        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let changed = transaction.execute(
            "UPDATE requests
            SET status = 'playing'
            WHERE id = ?1
            AND status IN ('played', 'skipped')
            AND resolved_at IS NOT NULL
            AND EXISTS (
                SELECT 1 FROM recordings
                WHERE recordings.id = requests.recording_id
                AND recordings.cache_id IS NOT NULL
            )
            AND NOT EXISTS (
                SELECT 1 FROM requests
                WHERE status IN ('ready', 'playing')
            )
            AND NOT EXISTS (
                SELECT 1 FROM requests AS active
                WHERE active.url = requests.url
                AND active.status IN (
                    'pending', 'resolving', 'resolved'
                )
            )",
            params![id],
        )?;

        if changed != 1 {
            return Ok(false)
        }

        transaction.execute("DELETE FROM skip_votes WHERE request_id = ?1", params![id])?;

        Self::clear_recording_votes(&transaction, id)?;

        transaction.commit()?;

        Ok(true)
    }
}

pub const SKIP_THRESHOLD: u32 = 3;

#[derive(Debug, PartialEq, Eq)]
pub enum SkipOutcome {
    Accepted(u32),
    Duplicate(u32),
    Requested,
    AlreadyRequested,
    NothingPlaying,
    InvalidVoter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlaybackOutcome {
    Played,
    Skipped,
    Failed,
}

impl Database {
    pub fn current_track(&self) -> Result<Option<ResolvedRequest>> {
        let id = {
            let mut statement = self.connection.prepare(
                "SELECT id FROM requests
                 WHERE status = 'playing'",
            )?;

            let mut rows = statement.query([])?;

            match rows.next()? {
                Some(row) => Some(row.get::<_, i64>(0)?),
                None => None,
            }
        };

        match id {
            Some(id) => {
                let track = self.get_resolved_request(id)?.ok_or(rusqlite::Error::InvalidQuery)?;

                Ok(Some(track))
            }

            None => Ok(None),
        }
    }

    pub fn claim_ready_request(&mut self) -> Result<Option<TrackRequest>> {
        // Avoid acquiring the writer lock during standby.
        let eligible: bool = self.connection.query_row(
            "SELECT EXISTS(
                SELECT 1 FROM requests WHERE status = 'ready'
            ) AND NOT EXISTS(
                SELECT 1 FROM requests WHERE status = 'playing'
            )",
            [],
            |row| row.get(0),
        )?;

        if !eligible {
            return Ok(None)
        }

        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let playing: bool = transaction.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM requests
                WHERE status = 'playing'
             )",
            [],
            |row| row.get(0),
        )?;

        if playing {
            return Ok(None)
        }

        let request = {
            let mut statement = transaction.prepare(
                "SELECT id, url, requested_by, requested_at, status
                 FROM requests
                 WHERE status = 'ready'
                 ORDER BY (
                     SELECT COUNT(*) FROM votes
                     WHERE request_id = requests.id
                 ) DESC, id ASC
                 LIMIT 1",
            )?;

            let mut rows = statement.query([])?;

            match rows.next()? {
                Some(row) => Some(Self::read_request(row)?),
                None => None,
            }
        };

        let Some(mut request) = request else { return Ok(None) };

        let changed = transaction.execute(
            "UPDATE requests
             SET status = 'playing'
             WHERE id = ?1 AND status = 'ready'",
            params![request.id],
        )?;

        if changed != 1 {
            return Err(rusqlite::Error::InvalidQuery)
        }

        Self::clear_recording_votes(&transaction, request.id)?;

        transaction.commit()?;

        request.status = "playing".into();

        Ok(Some(request))
    }

    pub fn skip_vote(&mut self, voter: &str) -> Result<SkipOutcome> {
        if voter.is_empty() || voter.chars().any(|c| c.is_control() || c.is_whitespace()) {
            return Ok(SkipOutcome::InvalidVoter)
        }

        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let id = {
            let mut statement = transaction.prepare(
                "SELECT id FROM requests
                 WHERE status = 'playing'",
            )?;

            let mut rows = statement.query([])?;

            match rows.next()? {
                Some(row) => Some(row.get::<_, i64>(0)?),
                None => None,
            }
        };

        let Some(id) = id else { return Ok(SkipOutcome::NothingPlaying) };

        let count: u32 = transaction.query_row(
            "SELECT COUNT(*) FROM skip_votes
             WHERE request_id = ?1",
            params![id],
            |row| row.get(0),
        )?;

        if count >= SKIP_THRESHOLD {
            return Ok(SkipOutcome::AlreadyRequested)
        }

        let changed = transaction.execute(
            "INSERT INTO skip_votes (request_id, voter)
             VALUES (?1, ?2)
             ON CONFLICT(request_id, voter) DO NOTHING",
            params![id, voter.to_ascii_lowercase()],
        )?;

        let count = count + changed as u32;

        transaction.commit()?;

        if changed == 0 {
            Ok(SkipOutcome::Duplicate(count))
        } else if count >= SKIP_THRESHOLD {
            Ok(SkipOutcome::Requested)
        } else {
            Ok(SkipOutcome::Accepted(count))
        }
    }

    pub fn skip_vote_count(&self, id: i64) -> Result<u32> {
        self.connection.query_row(
            "SELECT COUNT(*) FROM skip_votes
             WHERE request_id = ?1",
            params![id],
            |row| row.get(0),
        )
    }

    pub fn skip_requested(&self, id: i64) -> Result<bool> {
        self.connection.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM requests
                WHERE id = ?1
                AND status = 'playing'
                AND (
                    SELECT COUNT(*) FROM skip_votes
                    WHERE request_id = requests.id
                ) >= ?2
             )",
            params![id, SKIP_THRESHOLD],
            |row| row.get(0),
        )
    }

    pub fn handover_playback(&mut self, current_id: i64, next_id: i64) -> Result<bool> {
        if current_id == next_id {
            return Ok(false)
        }

        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let changed = transaction.execute(
            "UPDATE requests
            SET status = 'played',
                failure_reason = NULL
            WHERE id = ?1
            AND status = 'playing'
            AND (
                SELECT COUNT(*) FROM skip_votes
                WHERE request_id = ?1
            ) < ?2",
            params![current_id, SKIP_THRESHOLD],
        )?;

        if changed != 1 {
            return Ok(false)
        }

        let changed = transaction.execute(
            "UPDATE requests
            SET status = 'playing'
            WHERE id = ?1
            AND EXISTS (
                SELECT 1 FROM recordings
                WHERE recordings.id = requests.recording_id
                AND recordings.cache_id IS NOT NULL
            )
            AND (
                status = 'ready'
                OR (
                    status IN ('played', 'skipped')
                    AND resolved_at IS NOT NULL
                    AND NOT EXISTS (
                        SELECT 1 FROM requests
                        WHERE status = 'ready'
                    )
                    AND NOT EXISTS (
                        SELECT 1 FROM requests AS active
                        WHERE active.url = requests.url
                        AND active.status IN (
                            'pending', 'resolving', 'resolved'
                        )
                    )
                )
            )",
            params![next_id],
        )?;

        if changed != 1 {
            return Ok(false)
        }

        transaction.execute("DELETE FROM skip_votes WHERE request_id = ?1", params![next_id])?;

        Self::clear_recording_votes(&transaction, next_id)?;

        transaction.commit()?;

        Ok(true)
    }

    pub fn finish_playback(&self, id: i64, outcome: PlaybackOutcome) -> Result<bool> {
        let (status, reason) = match outcome {
            PlaybackOutcome::Played => ("played", None),
            PlaybackOutcome::Skipped => ("skipped", None),
            PlaybackOutcome::Failed => ("failed", Some("Playback failed")),
        };

        let changed = self.connection.execute(
            "UPDATE requests
             SET status = ?2,
                 failure_reason = ?3
             WHERE id = ?1 AND status = 'playing'
             AND (
                 ?2 != 'skipped'
                 OR (
                     SELECT COUNT(*) FROM skip_votes
                     WHERE request_id = requests.id
                 ) >= ?4
             )",
            params![id, status, reason, SKIP_THRESHOLD],
        )?;

        Ok(changed == 1)
    }

    pub fn recover_interrupted_playback(&mut self) -> Result<usize> {
        let transaction =
            self.connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

        transaction.execute(
            "DELETE FROM skip_votes
             WHERE request_id IN (
                 SELECT id FROM requests
                 WHERE status = 'playing'
             )",
            [],
        )?;

        let changed = transaction.execute(
            "UPDATE requests
             SET status = 'ready'
             WHERE status = 'playing'",
            [],
        )?;

        transaction.commit()?;

        Ok(changed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn busy_error() -> rusqlite::Error {
        rusqlite::Error::SqliteFailure(rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_BUSY), None)
    }

    #[test]
    fn media_database_returns_success_without_retry() {
        let mut attempts = 0;

        let result = retry_busy("test_success", || {
            attempts += 1;

            Ok(42)
        });

        assert_eq!(result.unwrap(), 42);
        assert_eq!(attempts, 1);
    }

    #[test]
    fn media_database_recovers_after_temporary_contention() {
        let mut attempts = 0;

        let result = retry_busy("test_contention", || {
            attempts += 1;

            if attempts < 3 {
                return Err(busy_error())
            }

            Ok(42)
        });

        assert_eq!(result.unwrap(), 42);
        assert_eq!(attempts, 3);
    }

    #[test]
    fn media_database_limits_persistent_contention() {
        let mut attempts = 0;

        let result: Result<()> = retry_busy("test_persistent", || {
            attempts += 1;

            Err(busy_error())
        });

        assert_eq!(attempts, MEDIA_RETRY_DELAYS_MS.len() + 1);

        assert_eq!(
            result.unwrap_err().sqlite_error_code(),
            Some(rusqlite::ErrorCode::DatabaseBusy),
        );
    }

    #[test]
    fn media_database_propagates_unrelated_errors() {
        let mut attempts = 0;

        let result: Result<()> = retry_busy("test_invalid_query", || {
            attempts += 1;

            Err(rusqlite::Error::InvalidQuery)
        });

        assert!(matches!(result, Err(rusqlite::Error::InvalidQuery)));
        assert_eq!(attempts, 1);
    }

    #[test]
    fn initializes_schema() {
        let database = Database::open_in_memory().unwrap();

        let version: i64 =
            database.connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();

        assert_eq!(version, schema::SCHEMA_VERSION);
    }

    #[test]
    fn inserts_request() {
        let database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert!(id > 0);
    }

    #[test]
    fn retrieves_request() {
        let database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert_eq!(
            database.get_request(id).unwrap(),
            Some(TrackRequest {
                id,
                url: "https://example.org/track".into(),
                requested_by: "alice".into(),
                requested_at: 1000,
                status: "pending".into(),
            })
        );
    }

    #[test]
    fn returns_none_for_missing_request() {
        let database = Database::open_in_memory().unwrap();

        assert_eq!(database.get_request(42).unwrap(), None);
    }

    #[test]
    fn lists_pending_requests_in_order() {
        let database = Database::open_in_memory().unwrap();

        let first = database.insert_request("https://example.org/first", "alice", 1000).unwrap();

        let second = database.insert_request("https://example.org/second", "bob", 1001).unwrap();

        let requests = database.pending_requests(10).unwrap();

        assert_eq!(requests.len(), 2);
        assert_eq!(requests[0].id, first);
        assert_eq!(requests[1].id, second);
    }

    #[test]
    fn limits_pending_requests() {
        let database = Database::open_in_memory().unwrap();

        for _ in 0..3 {
            database.insert_request("https://example.org/track", "alice", 1000).unwrap();
        }

        assert_eq!(database.pending_requests(2).unwrap().len(), 2);
    }

    #[test]
    fn returns_empty_queue() {
        let database = Database::open_in_memory().unwrap();

        assert!(database.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn rejects_empty_url() {
        let database = Database::open_in_memory().unwrap();

        assert!(database.insert_request("", "alice", 1000).is_err());
    }

    #[test]
    fn rejects_empty_requester() {
        let database = Database::open_in_memory().unwrap();

        assert!(database.insert_request("https://example.org/track", "", 1000).is_err());
    }

    #[test]
    fn rejects_negative_timestamp() {
        let database = Database::open_in_memory().unwrap();

        assert!(database.insert_request("https://example.org/track", "alice", -1).is_err());
    }

    #[test]
    fn preserves_literal_input() {
        let database = Database::open_in_memory().unwrap();
        let url = "https://example.org/track?title=it's-music";

        let id = database.insert_request(url, "alice", 1000).unwrap();

        assert_eq!(database.get_request(id).unwrap().unwrap().url, url);
    }

    #[test]
    fn rejects_unsupported_schema_version() {
        let connection = Connection::open_in_memory().unwrap();

        connection.pragma_update(None, "user_version", 99).unwrap();

        assert!(Database::initialize(connection).is_err());
    }

    #[test]
    fn admits_new_request() {
        let mut database = Database::open_in_memory().unwrap();

        let result =
            database.admit_request("https://example.org/track", "alice", 1000, 100).unwrap();

        assert_eq!(result, Admission::Accepted(1));
        assert_eq!(database.pending_requests(10).unwrap().len(), 1);
    }

    #[test]
    fn detects_duplicate_active_request() {
        let mut database = Database::open_in_memory().unwrap();

        let first =
            database.admit_request("https://example.org/track", "alice", 1000, 100).unwrap();

        let second = database.admit_request("https://example.org/track", "bob", 1001, 100).unwrap();

        assert_eq!(first, Admission::Accepted(1));
        assert_eq!(second, Admission::Duplicate(1));
        assert_eq!(database.pending_requests(10).unwrap().len(), 1);
    }

    #[test]
    fn enforces_queue_capacity() {
        let mut database = Database::open_in_memory().unwrap();

        database.admit_request("https://example.org/first", "alice", 1000, 1).unwrap();

        let result = database.admit_request("https://example.org/second", "bob", 1001, 1).unwrap();

        assert_eq!(result, Admission::QueueFull);
        assert_eq!(database.pending_requests(10).unwrap().len(), 1);
    }

    #[test]
    fn detects_duplicate_when_queue_is_full() {
        let mut database = Database::open_in_memory().unwrap();

        database.admit_request("https://example.org/track", "alice", 1000, 1).unwrap();

        let result = database.admit_request("https://example.org/track", "bob", 1001, 1).unwrap();

        assert_eq!(result, Admission::Duplicate(1));
    }

    #[test]
    fn accepts_previously_played_track() {
        let mut database = Database::open_in_memory().unwrap();

        database.admit_request("https://example.org/track", "alice", 1000, 1).unwrap();

        database
            .connection
            .execute("UPDATE requests SET status = 'played' WHERE id = 1", [])
            .unwrap();

        let result = database.admit_request("https://example.org/track", "bob", 1001, 1).unwrap();

        assert_eq!(result, Admission::Accepted(2));
    }

    #[test]
    fn rejects_requests_with_zero_capacity() {
        let mut database = Database::open_in_memory().unwrap();

        let result = database.admit_request("https://example.org/track", "alice", 1000, 0).unwrap();

        assert_eq!(result, Admission::QueueFull);
        assert!(database.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn enforces_per_user_request_limit() {
        let mut database = Database::open_in_memory().unwrap();

        for index in 0..MAX_OUTSTANDING_REQUESTS {
            let url = format!("https://example.org/track-{index}");

            assert!(matches!(
                database.admit_request(&url, "alice", 1000, 100).unwrap(),
                Admission::Accepted(_)
            ));
        }

        assert_eq!(
            database.admit_request("https://example.org/extra", "alice", 1001, 100).unwrap(),
            Admission::UserLimitReached
        );
    }

    #[test]
    fn compares_requester_limits_case_insensitively() {
        let mut database = Database::open_in_memory().unwrap();

        for index in 0..MAX_OUTSTANDING_REQUESTS {
            let url = format!("https://example.org/track-{index}");

            database.admit_request(&url, "Alice", 1000, 100).unwrap();
        }

        assert_eq!(
            database.admit_request("https://example.org/extra", "ALICE", 1001, 100).unwrap(),
            Admission::UserLimitReached
        );
    }

    #[test]
    fn maintains_independent_requester_limits() {
        let mut database = Database::open_in_memory().unwrap();

        for index in 0..MAX_OUTSTANDING_REQUESTS {
            let url = format!("https://example.org/track-{index}");

            database.admit_request(&url, "alice", 1000, 100).unwrap();
        }

        assert!(matches!(
            database.admit_request("https://example.org/bob-track", "bob", 1001, 100).unwrap(),
            Admission::Accepted(_)
        ));
    }

    #[test]
    fn releases_request_slot_after_playback_starts() {
        let mut database = Database::open_in_memory().unwrap();

        for index in 0..MAX_OUTSTANDING_REQUESTS {
            let url = format!("https://example.org/track-{index}");

            database.admit_request(&url, "alice", 1000, 100).unwrap();
        }

        database
            .connection
            .execute("UPDATE requests SET status = 'playing' WHERE id = 1", [])
            .unwrap();

        assert!(matches!(
            database.admit_request("https://example.org/extra", "alice", 1001, 100).unwrap(),
            Admission::Accepted(_)
        ));
    }

    #[test]
    fn preserves_duplicate_detection_at_user_limit() {
        let mut database = Database::open_in_memory().unwrap();

        for index in 0..MAX_OUTSTANDING_REQUESTS {
            let url = format!("https://example.org/track-{index}");

            database.admit_request(&url, "alice", 1000, 100).unwrap();
        }

        assert_eq!(
            database.admit_request("https://example.org/track-0", "alice", 1001, 100).unwrap(),
            Admission::Duplicate(1)
        );
    }

    #[test]
    fn counts_all_waiting_request_states() {
        let mut database = Database::open_in_memory().unwrap();

        for index in 0..MAX_OUTSTANDING_REQUESTS {
            let url = format!("https://example.org/track-{index}");

            database.admit_request(&url, "alice", 1000, 100).unwrap();
        }

        database
            .connection
            .execute_batch(
                "UPDATE requests SET status = 'resolving' WHERE id = 1;
                 UPDATE requests SET status = 'resolved' WHERE id = 2;
                 UPDATE requests SET status = 'ready' WHERE id = 3;",
            )
            .unwrap();

        assert_eq!(
            database.admit_request("https://example.org/extra", "alice", 1001, 100).unwrap(),
            Admission::UserLimitReached
        );
    }

    fn track_metadata() -> TrackMetadata {
        TrackMetadata::new(
            "test".into(),
            "track-1".into(),
            "Example Track".into(),
            Some("Example Artist".into()),
            7200,
        )
        .unwrap()
    }

    #[test]
    fn claims_pending_request() {
        let mut database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        let request = database.claim_pending_request().unwrap().unwrap();

        assert_eq!(request.id, id);
        assert_eq!(request.status, "resolving");
        assert!(database.pending_requests(10).unwrap().is_empty());
    }

    #[test]
    fn does_not_claim_request_twice() {
        let mut database = Database::open_in_memory().unwrap();

        database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert!(database.claim_pending_request().unwrap().is_some());
        assert!(database.claim_pending_request().unwrap().is_none());
    }

    #[test]
    fn claims_requests_in_order() {
        let mut database = Database::open_in_memory().unwrap();

        for url in ["https://example.org/first", "https://example.org/second"] {
            database.insert_request(url, "alice", 1000).unwrap();
        }

        assert_eq!(database.claim_pending_request().unwrap().unwrap().id, 1);
        assert_eq!(database.claim_pending_request().unwrap().unwrap().id, 2);
    }

    #[test]
    fn persists_resolved_metadata() {
        let mut database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        database.claim_pending_request().unwrap();

        let metadata = track_metadata();

        assert!(database.complete_resolution(id, &metadata, 1001).unwrap());

        assert_eq!(
            database.get_resolved_request(id).unwrap(),
            Some(ResolvedRequest { request_id: id, metadata, resolved_at: 1001 })
        );

        assert_eq!(database.get_request(id).unwrap().unwrap().status, "resolved");
    }

    #[test]
    fn rejects_resolution_of_pending_request() {
        let database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert!(!database.complete_resolution(id, &track_metadata(), 1001).unwrap());
        assert!(database.get_resolved_request(id).unwrap().is_none());
    }

    #[test]
    fn records_resolution_failure() {
        let mut database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        database.claim_pending_request().unwrap();

        assert!(database.fail_resolution(id, "Source is unavailable").unwrap());

        let reason: String = database
            .connection
            .query_row("SELECT failure_reason FROM requests WHERE id = ?1", params![id], |row| {
                row.get(0)
            })
            .unwrap();

        assert_eq!(reason, "Source is unavailable");
        assert_eq!(database.get_request(id).unwrap().unwrap().status, "failed");
    }

    #[test]
    fn rejects_failure_of_pending_request() {
        let database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert!(!database.fail_resolution(id, "Unavailable").unwrap());
    }

    #[test]
    fn recovers_interrupted_resolution() {
        let mut database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        database.claim_pending_request().unwrap();

        assert_eq!(database.recover_interrupted_resolutions().unwrap(), 1);
        assert_eq!(database.get_request(id).unwrap().unwrap().status, "pending");
        assert_eq!(database.claim_pending_request().unwrap().unwrap().id, id);
    }

    #[test]
    fn recovery_preserves_resolved_requests() {
        let mut database = Database::open_in_memory().unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        database.claim_pending_request().unwrap();
        database.complete_resolution(id, &track_metadata(), 1001).unwrap();

        assert_eq!(database.recover_interrupted_resolutions().unwrap(), 0);
        assert_eq!(database.get_request(id).unwrap().unwrap().status, "resolved");
    }

    #[test]
    fn resolved_request_remains_active() {
        let mut database = Database::open_in_memory().unwrap();

        database.admit_request("https://example.org/track", "alice", 1000, 1).unwrap();

        database.claim_pending_request().unwrap();
        database.complete_resolution(1, &track_metadata(), 1001).unwrap();

        assert_eq!(
            database.admit_request("https://example.org/track", "bob", 1002, 1).unwrap(),
            Admission::Duplicate(1)
        );

        assert_eq!(
            database.admit_request("https://example.org/other", "bob", 1002, 1).unwrap(),
            Admission::QueueFull
        );
    }

    #[test]
    fn canonicalizes_resolving_share_request() {
        let mut database = Database::open_in_memory().unwrap();

        let id =
            database.insert_request("https://on.soundcloud.com/AbCd1234", "alice", 1000).unwrap();

        database.claim_pending_request().unwrap();

        assert!(database
            .canonicalize_resolving_request(id, "https://soundcloud.com/artist/track",)
            .unwrap());

        let request = database.get_request(id).unwrap().unwrap();

        assert_eq!(request.url, "https://soundcloud.com/artist/track");

        assert_eq!(request.status, "resolving");
    }

    #[test]
    fn rejects_duplicate_canonical_share_request() {
        let mut database = Database::open_in_memory().unwrap();

        let alias =
            database.insert_request("https://on.soundcloud.com/AbCd1234", "alice", 1000).unwrap();

        let canonical =
            database.insert_request("https://soundcloud.com/artist/track", "bob", 1001).unwrap();

        database.claim_pending_request().unwrap();

        assert!(!database
            .canonicalize_resolving_request(alias, "https://soundcloud.com/artist/track",)
            .unwrap());

        assert_eq!(database.get_request(alias).unwrap().unwrap().status, "failed");

        assert_eq!(database.get_request(canonical).unwrap().unwrap().status, "pending");
    }

    #[test]
    fn rejects_canonicalization_of_pending_request() {
        let mut database = Database::open_in_memory().unwrap();

        let id =
            database.insert_request("https://on.soundcloud.com/AbCd1234", "alice", 1000).unwrap();

        assert!(database
            .canonicalize_resolving_request(id, "https://soundcloud.com/artist/track",)
            .is_err());

        assert_eq!(
            database.get_request(id).unwrap().unwrap().url,
            "https://on.soundcloud.com/AbCd1234"
        );
    }
}
