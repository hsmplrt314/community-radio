use std::{
    fs::{self, DirBuilder},
    io,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use community_radio::{
    database::{Database, VoteOutcome},
    resolver::TrackMetadata,
};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

struct TestDirectory {
    path: PathBuf,
}

impl TestDirectory {
    fn new() -> Self {
        loop {
            let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);

            let path = std::env::temp_dir()
                .join(format!("community-radio-voting-{}-{id}", std::process::id()));

            match DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Self { path },
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(err) => panic!("Failed creating test directory: {err}"),
            }
        }
    }

    fn database_path(&self) -> PathBuf {
        self.path.join("radio.sqlite3")
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn database() -> Database {
    Database::open_in_memory().unwrap()
}

fn request(database: &Database) -> i64 {
    database.insert_request("https://example.org/track", "alice", 1000).unwrap()
}

fn metadata() -> TrackMetadata {
    TrackMetadata::new("test".into(), "track-1".into(), "Example Track".into(), None, 240).unwrap()
}

fn resolved_request(database: &mut Database) -> i64 {
    let id = request(database);

    assert_eq!(database.claim_pending_request().unwrap().unwrap().id, id);

    assert!(database.complete_resolution(id, &metadata(), 1001).unwrap());

    id
}

#[test]
fn accepts_first_vote() {
    let mut database = database();
    let id = request(&database);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));

    assert_eq!(database.vote_count(id).unwrap(), 1);
}

#[test]
fn accepts_distinct_voters() {
    let mut database = database();
    let id = request(&database);

    database.vote(id, "alice").unwrap();

    assert_eq!(database.vote(id, "bob").unwrap(), VoteOutcome::Accepted(2));
}

#[test]
fn rejects_duplicate_vote() {
    let mut database = database();
    let id = request(&database);

    database.vote(id, "alice").unwrap();

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Duplicate(1));
}

#[test]
fn compares_voters_case_insensitively() {
    let mut database = database();
    let id = request(&database);

    database.vote(id, "Alice").unwrap();

    assert_eq!(database.vote(id, "ALICE").unwrap(), VoteOutcome::Duplicate(1));
}

#[test]
fn allows_voting_for_multiple_tracks() {
    let mut database = database();

    let first = request(&database);
    let second = request(&database);

    assert_eq!(database.vote(first, "alice").unwrap(), VoteOutcome::Accepted(1));

    assert_eq!(database.vote(second, "alice").unwrap(), VoteOutcome::Accepted(1));
}

#[test]
fn rejects_missing_track() {
    let mut database = database();

    assert_eq!(database.vote(42, "alice").unwrap(), VoteOutcome::NotFound);
}

#[test]
fn rejects_invalid_voter() {
    let mut database = database();
    let id = request(&database);

    for voter in ["", " ", "alice bob", "alice\n"] {
        assert_eq!(database.vote(id, voter).unwrap(), VoteOutcome::InvalidVoter);
    }

    assert_eq!(database.vote_count(id).unwrap(), 0);
}

#[test]
fn accepts_votes_during_resolution() {
    let mut database = database();
    let id = request(&database);

    database.claim_pending_request().unwrap();

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));
}

#[test]
fn accepts_votes_for_resolved_tracks() {
    let mut database = database();
    let id = resolved_request(&mut database);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));
}

#[test]
fn accepts_votes_for_ready_tracks() {
    let mut database = database();
    let id = resolved_request(&mut database);

    database.complete_preparation(id).unwrap();

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));
}

#[test]
fn rejects_votes_for_failed_tracks() {
    let mut database = database();
    let id = request(&database);

    database.claim_pending_request().unwrap();
    database.fail_resolution(id, "Unavailable").unwrap();

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::NotEligible);
}

#[test]
fn ranks_requests_by_vote_count() {
    let mut database = database();

    let first = request(&database);
    let second = request(&database);
    let third = request(&database);

    database.vote(second, "alice").unwrap();
    database.vote(third, "alice").unwrap();
    database.vote(third, "bob").unwrap();

    let queue = database.ranked_queue(10).unwrap();

    assert_eq!(queue[0].request.id, third);
    assert_eq!(queue[0].votes, 2);
    assert_eq!(queue[1].request.id, second);
    assert_eq!(queue[1].votes, 1);
    assert_eq!(queue[2].request.id, first);
    assert_eq!(queue[2].votes, 0);
}

#[test]
fn preserves_fifo_for_equal_votes() {
    let mut database = database();

    let first = request(&database);
    let second = request(&database);

    database.vote(second, "alice").unwrap();
    database.vote(first, "bob").unwrap();

    let queue = database.ranked_queue(10).unwrap();

    assert_eq!(queue[0].request.id, first);
    assert_eq!(queue[1].request.id, second);
}

#[test]
fn preserves_fifo_without_votes() {
    let database = database();

    let first = request(&database);
    let second = request(&database);

    let queue = database.ranked_queue(10).unwrap();

    assert_eq!(queue[0].request.id, first);
    assert_eq!(queue[1].request.id, second);
}

#[test]
fn limits_ranked_queue() {
    let database = database();

    for _ in 0..3 {
        request(&database);
    }

    assert_eq!(database.ranked_queue(2).unwrap().len(), 2);
}

#[test]
fn prioritizes_metadata_resolution() {
    let mut database = database();

    let first = request(&database);
    let second = request(&database);

    database.vote(second, "alice").unwrap();

    assert_eq!(database.claim_pending_request().unwrap().unwrap().id, second);

    assert_eq!(database.claim_pending_request().unwrap().unwrap().id, first);
}

#[test]
fn prioritizes_audio_preparation() {
    let mut database = database();

    let first = resolved_request(&mut database);
    let second = resolved_request(&mut database);

    database.vote(second, "alice").unwrap();

    assert_eq!(database.next_resolved_request().unwrap().unwrap().id, second);

    database.complete_preparation(second).unwrap();

    assert_eq!(database.next_resolved_request().unwrap().unwrap().id, first);
}

#[test]
fn prioritizes_ready_tracks() {
    let mut database = database();

    let first = resolved_request(&mut database);
    let second = resolved_request(&mut database);

    database.complete_preparation(first).unwrap();
    database.complete_preparation(second).unwrap();

    database.vote(second, "alice").unwrap();

    assert_eq!(database.next_ready_request().unwrap().unwrap().id, second);
}

#[test]
fn excludes_unprepared_tracks_from_ready_selection() {
    let mut database = database();

    let ready = resolved_request(&mut database);
    database.complete_preparation(ready).unwrap();

    let pending = request(&database);

    database.vote(pending, "alice").unwrap();
    database.vote(pending, "bob").unwrap();

    assert_eq!(database.next_ready_request().unwrap().unwrap().id, ready);
}

#[test]
fn preserves_votes_after_reopening() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let id = {
        let mut database = Database::open(&path).unwrap();
        let id = request(&database);

        database.vote(id, "alice").unwrap();

        id
    };

    let mut database = Database::open(&path).unwrap();

    assert_eq!(database.vote_count(id).unwrap(), 1);

    assert_eq!(database.vote(id, "ALICE").unwrap(), VoteOutcome::Duplicate(1));
}

#[test]
fn prevents_duplicate_votes_across_connections() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut first = Database::open(&path).unwrap();
    let mut second = Database::open(&path).unwrap();

    let id = request(&first);

    assert_eq!(first.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));

    assert_eq!(second.vote(id, "alice").unwrap(), VoteOutcome::Duplicate(1));
}

#[test]
fn migrates_v2_database_without_losing_metadata() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let id = {
        let mut database = Database::open(&path).unwrap();

        let id = resolved_request(&mut database);
        database.complete_preparation(id).unwrap();

        id
    };

    {
        let connection = rusqlite::Connection::open(&path).unwrap();

        connection
            .execute_batch(
                "DROP TABLE recording_votes;
                 DROP INDEX requests_recording_id;
                 ALTER TABLE requests DROP COLUMN recording_id;
                 DROP TABLE recordings;
                 DROP TABLE shuffle_state;
                 DROP TABLE skip_votes;
                 DROP INDEX requests_single_playing;
                 DROP TABLE votes;
                 PRAGMA user_version = 2;",
            )
            .unwrap();
    }

    let mut database = Database::open(&path).unwrap();

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "ready");

    assert_eq!(database.get_resolved_request(id).unwrap().unwrap().metadata, metadata());

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));

    let connection = rusqlite::Connection::open(&path).unwrap();

    let version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();

    assert_eq!(version, 6);
}
