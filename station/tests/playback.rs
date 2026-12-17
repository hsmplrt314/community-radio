use std::{
    fs::{self, DirBuilder},
    io,
    os::unix::fs::DirBuilderExt,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use community_radio::{
    cache::AudioCache,
    controller::Controller,
    database::{Database, PlaybackOutcome, SkipOutcome, VoteOutcome},
    request::RequestService,
    resolver::TrackMetadata,
    router::Router,
    session::IncomingMessage,
    source::SourcePolicy,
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
                .join(format!("community-radio-playback-{}-{id}", std::process::id()));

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

fn metadata() -> TrackMetadata {
    TrackMetadata::new("test".into(), "track-1".into(), "Example Track".into(), None, 240).unwrap()
}

fn ready_request(database: &mut Database) -> i64 {
    let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

    assert_eq!(database.claim_pending_request().unwrap().unwrap().id, id);
    assert!(database.complete_resolution(id, &metadata(), 1001).unwrap());

    if database.recording_cache_id(id).unwrap().is_none() {
        assert!(database.set_recording_cache(id, id).unwrap());
    }

    assert!(database.complete_preparation(id).unwrap());

    id
}

fn playing_request(database: &mut Database) -> i64 {
    let id = ready_request(database);

    assert_eq!(database.claim_ready_request().unwrap().unwrap().id, id);

    id
}

fn request_skip(database: &mut Database) {
    assert_eq!(database.skip_vote("alice").unwrap(), SkipOutcome::Accepted(1));
    assert_eq!(database.skip_vote("bob").unwrap(), SkipOutcome::Accepted(2));
    assert_eq!(database.skip_vote("carol").unwrap(), SkipOutcome::Requested);
}

fn controller(database: Database) -> Controller {
    Controller::new(
        Router::new("#drk-radio".into(), vec!["#random".into()]),
        RequestService::new(database, SourcePolicy::new(vec!["example.org".into()]), 100),
    )
}

fn message(nickname: &str, channel: &str, body: &str) -> IncomingMessage {
    IncomingMessage { nickname: nickname.into(), channel: channel.into(), body: body.into() }
}

#[test]
fn reports_no_current_track() {
    let database = database();

    assert!(database.current_track().unwrap().is_none());
}

#[test]
fn reports_no_ready_track() {
    let mut database = database();

    assert!(database.claim_ready_request().unwrap().is_none());
}

#[test]
fn empty_playback_queue_does_not_require_writer_lock() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let mut writer = rusqlite::Connection::open(&path).unwrap();

    let transaction =
        writer.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();

    assert!(database.claim_ready_request().unwrap().is_none());

    transaction.rollback().unwrap();

    let id = ready_request(&mut database);

    let request = database.claim_ready_request().unwrap().unwrap();

    assert_eq!(request.id, id);
    assert_eq!(request.status, "playing");
}

#[test]
fn active_playback_does_not_require_another_writer_lock() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();

    let current = playing_request(&mut database);
    let next = ready_request(&mut database);

    let mut writer = rusqlite::Connection::open(&path).unwrap();

    let transaction =
        writer.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();

    assert!(database.claim_ready_request().unwrap().is_none());

    transaction.rollback().unwrap();

    assert_eq!(database.get_request(current).unwrap().unwrap().status, "playing");
    assert_eq!(database.get_request(next).unwrap().unwrap().status, "ready");

    assert!(database.finish_playback(current, PlaybackOutcome::Played).unwrap());

    let request = database.claim_ready_request().unwrap().unwrap();

    assert_eq!(request.id, next);
    assert_eq!(request.status, "playing");
}

#[test]
fn claims_ready_track() {
    let mut database = database();
    let id = ready_request(&mut database);

    let request = database.claim_ready_request().unwrap().unwrap();

    assert_eq!(request.id, id);
    assert_eq!(request.status, "playing");
    assert_eq!(database.ready_count().unwrap(), 0);
}

#[test]
fn retrieves_current_track_metadata() {
    let mut database = database();
    let id = playing_request(&mut database);

    let track = database.current_track().unwrap().unwrap();

    assert_eq!(track.request_id, id);
    assert_eq!(track.metadata, metadata());
}

#[test]
fn claims_highest_ranked_ready_track() {
    let mut database = database();

    ready_request(&mut database);
    let second = ready_request(&mut database);

    database.vote(second, "alice").unwrap();

    assert_eq!(database.claim_ready_request().unwrap().unwrap().id, second);
}

#[test]
fn preserves_fifo_for_equal_votes() {
    let mut database = database();

    let first = ready_request(&mut database);
    let second = ready_request(&mut database);

    database.vote(first, "alice").unwrap();
    database.vote(second, "bob").unwrap();

    assert_eq!(database.claim_ready_request().unwrap().unwrap().id, first);
}

#[test]
fn prevents_multiple_playing_tracks() {
    let mut database = database();

    playing_request(&mut database);
    ready_request(&mut database);

    assert!(database.claim_ready_request().unwrap().is_none());
}

#[test]
fn prevents_multiple_claims_across_connections() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut first = Database::open(&path).unwrap();
    let mut second = Database::open(&path).unwrap();

    let id = ready_request(&mut first);
    ready_request(&mut first);

    assert_eq!(first.claim_ready_request().unwrap().unwrap().id, id);
    assert!(second.claim_ready_request().unwrap().is_none());
}

#[test]
fn enforces_single_playing_track_in_schema() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();

    playing_request(&mut database);
    let second = ready_request(&mut database);

    let connection = rusqlite::Connection::open(&path).unwrap();

    let result =
        connection.execute("UPDATE requests SET status = 'playing' WHERE id = ?1", [second]);

    assert!(result.is_err());
}

#[test]
fn rejects_skip_without_playback() {
    let mut database = database();

    assert_eq!(database.skip_vote("alice").unwrap(), SkipOutcome::NothingPlaying);
}

#[test]
fn accepts_first_skip_vote() {
    let mut database = database();
    let id = playing_request(&mut database);

    assert_eq!(database.skip_vote("alice").unwrap(), SkipOutcome::Accepted(1));

    assert_eq!(database.skip_vote_count(id).unwrap(), 1);
    assert!(!database.skip_requested(id).unwrap());
}

#[test]
fn rejects_duplicate_skip_vote() {
    let mut database = database();
    let id = playing_request(&mut database);

    database.skip_vote("alice").unwrap();

    assert_eq!(database.skip_vote("alice").unwrap(), SkipOutcome::Duplicate(1));

    assert_eq!(database.skip_vote_count(id).unwrap(), 1);
}

#[test]
fn compares_skip_voters_case_insensitively() {
    let mut database = database();

    playing_request(&mut database);
    database.skip_vote("Alice").unwrap();

    assert_eq!(database.skip_vote("ALICE").unwrap(), SkipOutcome::Duplicate(1));
}

#[test]
fn rejects_invalid_skip_voter() {
    let mut database = database();
    let id = playing_request(&mut database);

    for voter in ["", " ", "alice bob", "alice\n"] {
        assert_eq!(database.skip_vote(voter).unwrap(), SkipOutcome::InvalidVoter);
    }

    assert_eq!(database.skip_vote_count(id).unwrap(), 0);
}

#[test]
fn requests_skip_at_threshold() {
    let mut database = database();
    let id = playing_request(&mut database);

    request_skip(&mut database);

    assert!(database.skip_requested(id).unwrap());
    assert_eq!(database.skip_vote_count(id).unwrap(), 3);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "playing");
}

#[test]
fn prevents_additional_votes_after_threshold() {
    let mut database = database();
    let id = playing_request(&mut database);

    request_skip(&mut database);

    assert_eq!(database.skip_vote("dave").unwrap(), SkipOutcome::AlreadyRequested);

    assert_eq!(database.skip_vote_count(id).unwrap(), 3);
}

#[test]
fn records_completed_playback() {
    let mut database = database();
    let id = playing_request(&mut database);

    assert!(database.finish_playback(id, PlaybackOutcome::Played).unwrap());

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "played");
    assert!(database.current_track().unwrap().is_none());
}

#[test]
fn records_skipped_playback() {
    let mut database = database();
    let id = playing_request(&mut database);

    request_skip(&mut database);

    assert!(database.finish_playback(id, PlaybackOutcome::Skipped).unwrap());

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "skipped");
    assert!(!database.skip_requested(id).unwrap());
    assert!(database.current_track().unwrap().is_none());
}

#[test]
fn rejects_skip_without_threshold() {
    let mut database = database();
    let id = playing_request(&mut database);

    database.skip_vote("alice").unwrap();

    assert!(!database.finish_playback(id, PlaybackOutcome::Skipped).unwrap());
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "playing");
}

#[test]
fn records_failed_playback() {
    let mut database = database();
    let id = playing_request(&mut database);

    assert!(database.finish_playback(id, PlaybackOutcome::Failed).unwrap());

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "failed");
    assert!(database.current_track().unwrap().is_none());
}

#[test]
fn rejects_completion_of_unclaimed_track() {
    let mut database = database();
    let id = ready_request(&mut database);

    assert!(!database.finish_playback(id, PlaybackOutcome::Played).unwrap());
}

#[test]
fn rejects_repeated_playback_completion() {
    let mut database = database();
    let id = playing_request(&mut database);

    assert!(database.finish_playback(id, PlaybackOutcome::Played).unwrap());
    assert!(!database.finish_playback(id, PlaybackOutcome::Played).unwrap());
}

#[test]
fn isolates_skip_votes_between_tracks() {
    let mut database = database();

    let first = playing_request(&mut database);
    let second = ready_request(&mut database);

    request_skip(&mut database);
    database.finish_playback(first, PlaybackOutcome::Skipped).unwrap();

    assert_eq!(database.claim_ready_request().unwrap().unwrap().id, second);

    assert_eq!(database.skip_vote_count(second).unwrap(), 0);
    assert!(!database.skip_requested(second).unwrap());

    assert_eq!(database.skip_vote("alice").unwrap(), SkipOutcome::Accepted(1));
}

#[test]
fn rejects_upvotes_for_playing_track() {
    let mut database = database();
    let id = playing_request(&mut database);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::NotEligible);
}

#[test]
fn recovers_interrupted_playback() {
    let mut database = database();
    let id = playing_request(&mut database);

    database.skip_vote("alice").unwrap();

    assert_eq!(database.recover_interrupted_playback().unwrap(), 1);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "ready");
    assert_eq!(database.skip_vote_count(id).unwrap(), 0);
    assert!(database.current_track().unwrap().is_none());
}

#[test]
fn failed_playback_recovery_preserves_skip_votes() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let id = playing_request(&mut database);

    assert_eq!(database.skip_vote("alice").unwrap(), SkipOutcome::Accepted(1));

    let connection = rusqlite::Connection::open(&path).unwrap();

    connection
        .execute_batch(
            "CREATE TRIGGER reject_playback_recovery
             BEFORE UPDATE OF status ON requests
             WHEN OLD.status = 'playing' AND NEW.status = 'ready'
             BEGIN
                 SELECT RAISE(ABORT, 'Simulated recovery failure');
             END;",
        )
        .unwrap();

    assert!(database.recover_interrupted_playback().is_err());

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "playing");
    assert_eq!(database.skip_vote_count(id).unwrap(), 1);

    connection.execute_batch("DROP TRIGGER reject_playback_recovery;").unwrap();

    assert_eq!(database.recover_interrupted_playback().unwrap(), 1);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "ready");
    assert_eq!(database.skip_vote_count(id).unwrap(), 0);

    assert_eq!(database.recover_interrupted_playback().unwrap(), 0);
}

#[test]
fn recovery_preserves_completed_tracks() {
    let mut database = database();
    let id = playing_request(&mut database);

    database.finish_playback(id, PlaybackOutcome::Played).unwrap();

    assert_eq!(database.recover_interrupted_playback().unwrap(), 0);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "played");
}

#[test]
fn preserves_skip_votes_after_reopening() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let id = {
        let mut database = Database::open(&path).unwrap();
        let id = playing_request(&mut database);

        database.skip_vote("alice").unwrap();

        id
    };

    let mut database = Database::open(&path).unwrap();

    assert_eq!(database.skip_vote_count(id).unwrap(), 1);

    assert_eq!(database.skip_vote("ALICE").unwrap(), SkipOutcome::Duplicate(1));
}

#[test]
fn migrates_v3_database_without_losing_votes() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let id = {
        let mut database = Database::open(&path).unwrap();
        let id = ready_request(&mut database);

        database.vote(id, "alice").unwrap();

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
                 PRAGMA user_version = 3;",
            )
            .unwrap();
    }

    let mut database = Database::open(&path).unwrap();

    assert_eq!(database.vote_count(id).unwrap(), 1);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "ready");

    assert_eq!(database.get_resolved_request(id).unwrap().unwrap().metadata, metadata());

    assert_eq!(database.claim_ready_request().unwrap().unwrap().id, id);

    assert_eq!(database.skip_vote("alice").unwrap(), SkipOutcome::Accepted(1));

    let connection = rusqlite::Connection::open(&path).unwrap();

    let version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();

    assert_eq!(version, 6);
}

#[test]
fn controller_reports_current_track() {
    let mut database = database();

    playing_request(&mut database);

    let mut controller = controller(database);

    let response = controller.handle(&message("alice", "#random", "!now")).unwrap();

    assert_eq!(response.channel, "#random");
    assert_eq!(response.body, "Playing now: #1 Example Track [4:00]");
}

#[test]
fn controller_accepts_skip_vote() {
    let mut database = database();

    playing_request(&mut database);

    let mut controller = controller(database);

    let response = controller.handle(&message("alice", "#random", "!skip")).unwrap();

    assert_eq!(response.body, "Skip vote recorded. Votes: 1/3.");
}

#[test]
fn controller_rejects_duplicate_skip_across_channels() {
    let mut database = database();

    playing_request(&mut database);

    let mut controller = controller(database);

    controller.handle(&message("alice", "#random", "!skip"));

    let response = controller.handle(&message("alice", "#drk-radio", "!skip")).unwrap();

    assert_eq!(response.body, "Already voted to skip. Votes: 1/3.");
}

#[test]
fn controller_reports_skip_threshold() {
    let mut database = database();

    playing_request(&mut database);

    let mut controller = controller(database);

    controller.handle(&message("alice", "#random", "!skip"));
    controller.handle(&message("bob", "#drk-radio", "!skip"));

    let response = controller.handle(&message("carol", "#random", "!skip")).unwrap();

    assert_eq!(response.body, "Skip threshold reached. Skip requested.");
}

#[test]
fn controller_ignores_skip_from_unconfigured_channel() {
    let mut database = database();

    playing_request(&mut database);

    let mut controller = controller(database);

    assert_eq!(controller.handle(&message("alice", "#other", "!skip")), None);

    let response = controller.handle(&message("alice", "#random", "!skip")).unwrap();

    assert_eq!(response.body, "Skip vote recorded. Votes: 1/3.");
}

#[test]
fn claims_completed_library_recording() {
    let mut database = database();
    let id = playing_request(&mut database);

    database.finish_playback(id, PlaybackOutcome::Played).unwrap();

    assert!(database.claim_library_track(id).unwrap());

    assert_eq!(database.current_track().unwrap().unwrap().request_id, id);
}

#[test]
fn prioritizes_community_request_over_library() {
    let mut database = database();
    let id = playing_request(&mut database);

    database.finish_playback(id, PlaybackOutcome::Played).unwrap();

    ready_request(&mut database);

    assert!(!database.claim_library_track(id).unwrap());
}

#[test]
fn resets_skip_votes_for_library_playback() {
    let mut database = database();
    let id = playing_request(&mut database);

    database.skip_vote("alice").unwrap();

    database.finish_playback(id, PlaybackOutcome::Played).unwrap();

    assert!(database.claim_library_track(id).unwrap());

    assert_eq!(database.skip_vote_count(id).unwrap(), 0);
}

#[test]
fn rejects_missing_library_recording() {
    let mut database = database();

    assert!(!database.claim_library_track(42).unwrap());
}

#[test]
fn excludes_unplayed_requests_from_library() {
    let mut database = database();

    ready_request(&mut database);

    assert!(database.library_candidates().unwrap().is_empty());
}

#[test]
fn retains_skipped_recording_in_library() {
    let mut database = database();
    let id = playing_request(&mut database);

    request_skip(&mut database);

    assert!(database.finish_playback(id, PlaybackOutcome::Skipped).unwrap());

    assert!(database.library_candidates().unwrap().iter().any(|track| track.id == id));

    assert!(database.claim_library_track(id).unwrap());
    assert_eq!(database.skip_vote_count(id).unwrap(), 0);
}

#[test]
fn crossfades_into_library_recording() {
    let mut database = database();
    let cached = playing_request(&mut database);

    database.finish_playback(cached, PlaybackOutcome::Played).unwrap();

    let current = playing_request(&mut database);

    assert!(database.handover_playback(current, cached).unwrap());

    assert_eq!(database.current_track().unwrap().unwrap().request_id, cached);

    assert_eq!(database.get_request(current).unwrap().unwrap().status, "played");
}

#[test]
fn rejects_library_handover_when_request_ready() {
    let mut database = database();
    let cached = playing_request(&mut database);

    database.finish_playback(cached, PlaybackOutcome::Played).unwrap();

    let current = playing_request(&mut database);

    ready_request(&mut database);

    assert!(!database.handover_playback(current, cached).unwrap());

    assert_eq!(database.current_track().unwrap().unwrap().request_id, current);
}

#[test]
fn excludes_current_recording_from_autodj_preview() {
    let mut database = database();

    let previous = playing_request(&mut database);

    assert!(database.finish_playback(previous, PlaybackOutcome::Played).unwrap());

    assert!(database.set_recording_cache(previous, previous).unwrap());

    database.record_playback(previous).unwrap();

    let current = playing_request(&mut database);

    assert_ne!(previous, current);

    assert_eq!(database.recording_id(previous).unwrap(), database.recording_id(current).unwrap());

    let upcoming = community_radio::library::Library::upcoming(&database, &[previous], 10).unwrap();

    assert!(upcoming.is_empty());
}

fn completed_library_recording(database: &mut Database) -> i64 {
    let id = playing_request(database);

    assert!(database.finish_playback(id, PlaybackOutcome::Played).unwrap());

    id
}

#[test]
fn accepts_library_recording_votes() {
    let mut database = database();

    let id = completed_library_recording(&mut database);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));

    assert_eq!(database.vote(id, "ALICE").unwrap(), VoteOutcome::Duplicate(1));

    assert_eq!(database.vote(id, "bob").unwrap(), VoteOutcome::Accepted(2));

    assert_eq!(database.recording_vote_count(id).unwrap(), 2);
}

#[test]
fn consumes_library_votes_when_claimed() {
    let mut database = database();

    let id = completed_library_recording(&mut database);

    database.vote(id, "alice").unwrap();

    assert!(database.claim_library_track(id).unwrap());

    assert_eq!(database.recording_vote_count(id).unwrap(), 0);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::NotEligible);
}

#[test]
fn permits_new_vote_after_library_playback() {
    let mut database = database();

    let id = completed_library_recording(&mut database);

    database.vote(id, "alice").unwrap();

    assert!(database.claim_library_track(id).unwrap());

    assert!(database.finish_playback(id, PlaybackOutcome::Played).unwrap());

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));
}

#[test]
fn clears_votes_when_recording_cache_is_invalidated() {
    let mut database = database();

    let id = completed_library_recording(&mut database);

    database.vote(id, "alice").unwrap();

    database.invalidate_recording_cache(id).unwrap();

    assert_eq!(database.recording_vote_count(id).unwrap(), 0);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::NotEligible);
}

#[test]
fn cached_audio_invalidation_persists_after_reopening() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let id = completed_library_recording(&mut database);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));

    let cache_id = database.recording_cache_id(id).unwrap().unwrap();
    let audio = cache.track_path(cache_id).unwrap();

    fs::write(&audio, b"damaged audio").unwrap();

    assert!(cache.contains(cache_id).unwrap());

    database.invalidate_cached_audio(id, &cache).unwrap();

    assert!(!audio.exists());

    drop(database);

    let mut database = Database::open(&path).unwrap();

    assert_eq!(database.recording_cache_id(id).unwrap(), None);
    assert_eq!(database.recording_vote_count(id).unwrap(), 0);
    assert!(database.recording_cache_initialized(id).unwrap());
    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::NotEligible);
}

#[test]
fn cached_audio_invalidation_requeues_dependent_requests() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let previous = completed_library_recording(&mut database);
    let next = ready_request(&mut database);

    let cache_id = database.recording_cache_id(previous).unwrap().unwrap();

    assert_eq!(database.recording_cache_id(next).unwrap(), Some(cache_id));

    fs::write(cache.track_path(cache_id).unwrap(), b"damaged audio").unwrap();

    database.invalidate_cached_audio(previous, &cache).unwrap();

    drop(database);

    let database = Database::open(&path).unwrap();

    assert_eq!(database.get_request(previous).unwrap().unwrap().status, "played");
    assert_eq!(database.get_request(next).unwrap().unwrap().status, "resolved");

    assert_eq!(database.recording_cache_id(previous).unwrap(), None);
    assert_eq!(database.recording_cache_id(next).unwrap(), None);
    assert!(!cache.contains(cache_id).unwrap());
}

#[test]
fn failed_cache_removal_preserves_database_state() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let id = completed_library_recording(&mut database);

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));

    let cache_id = database.recording_cache_id(id).unwrap().unwrap();
    let audio = cache.track_path(cache_id).unwrap();

    // A directory at the audio path forces file removal to fail.
    fs::create_dir(&audio).unwrap();

    assert!(database.invalidate_cached_audio(id, &cache).is_err());

    drop(database);

    let database = Database::open(&path).unwrap();

    assert_eq!(database.recording_cache_id(id).unwrap(), Some(cache_id));
    assert_eq!(database.recording_vote_count(id).unwrap(), 1);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "played");
    assert!(audio.is_dir());
}

#[test]
fn reconciliation_clears_missing_audio_after_playback_failure() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let id = playing_request(&mut database);
    let cache_id = database.recording_cache_id(id).unwrap().unwrap();

    fs::write(cache.track_path(cache_id).unwrap(), b"damaged audio").unwrap();

    assert!(database.finish_playback(id, PlaybackOutcome::Failed).unwrap());

    // Simulate interruption after removing audio but before committing invalidation.
    cache.remove(cache_id).unwrap();

    drop(database);

    let database = Database::open(&path).unwrap();

    assert_eq!(database.recording_cache_id(id).unwrap(), Some(cache_id));

    community_radio::library::Library::reconcile(&database, &cache).unwrap();

    assert_eq!(database.recording_cache_id(id).unwrap(), None);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "failed");
    assert!(database.recording_cache_initialized(id).unwrap());

    community_radio::library::Library::reconcile(&database, &cache).unwrap();

    assert_eq!(database.recording_cache_id(id).unwrap(), None);
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "failed");
}

#[test]
fn reconciliation_preserves_existing_audio_after_playback_failure() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let id = playing_request(&mut database);
    let cache_id = database.recording_cache_id(id).unwrap().unwrap();
    let audio = cache.track_path(cache_id).unwrap();

    fs::write(&audio, b"existing recording").unwrap();

    assert!(database.finish_playback(id, PlaybackOutcome::Failed).unwrap());

    drop(database);

    let database = Database::open(&path).unwrap();

    community_radio::library::Library::reconcile(&database, &cache).unwrap();

    assert_eq!(database.recording_cache_id(id).unwrap(), Some(cache_id));
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "failed");
    assert_eq!(fs::read(&audio).unwrap(), b"existing recording");
}

#[test]
fn prioritizes_voted_recording_without_advancing_shuffle() {
    let mut database = database();

    let id = completed_library_recording(&mut database);

    database.record_playback(id).unwrap();

    let cycle = database.current_shuffle_cycle().unwrap();

    database.vote(id, "alice").unwrap();

    let selected = community_radio::library::Library::select_persistent(&database, &[id]).unwrap();

    assert_eq!(selected, Some(id));

    assert_eq!(database.current_shuffle_cycle().unwrap(), cycle);
}

#[test]
fn prevents_duplicate_library_votes_across_aliases() {
    let mut database = database();

    let first = completed_library_recording(&mut database);
    let second = completed_library_recording(&mut database);

    assert_eq!(database.recording_id(first).unwrap(), database.recording_id(second).unwrap());

    assert_eq!(database.vote(first, "alice").unwrap(), VoteOutcome::Accepted(1));

    assert_eq!(database.vote(second, "ALICE").unwrap(), VoteOutcome::Duplicate(1));

    assert_eq!(database.recording_vote_count(second).unwrap(), 1);
}

#[test]
fn consumes_library_votes_during_handover() {
    let mut database = database();

    let next = completed_library_recording(&mut database);

    database.vote(next, "alice").unwrap();

    let current =
        database.insert_request("https://example.org/another-track", "bob", 2000).unwrap();

    database.claim_pending_request().unwrap();

    let metadata =
        TrackMetadata::new("test".into(), "track-2".into(), "Another Track".into(), None, 180)
            .unwrap();

    database.complete_resolution(current, &metadata, 2001).unwrap();

    database.complete_preparation(current).unwrap();
    database.claim_ready_request().unwrap();

    assert!(database.handover_playback(current, next).unwrap());

    assert_eq!(database.recording_vote_count(next).unwrap(), 0);

    assert_eq!(database.current_track().unwrap().unwrap().request_id, next);
}

#[test]
fn migrates_v5_database_without_losing_library() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let id = {
        let mut database = Database::open(&path).unwrap();

        completed_library_recording(&mut database)
    };

    {
        let connection = rusqlite::Connection::open(&path).unwrap();

        connection
            .execute_batch(
                "DROP TABLE recording_votes;
                 PRAGMA user_version = 5;",
            )
            .unwrap();
    }

    let mut database = Database::open(&path).unwrap();

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "played");

    assert_eq!(database.recording_cache_id(id).unwrap(), Some(id));

    assert_eq!(database.vote(id, "alice").unwrap(), VoteOutcome::Accepted(1));

    let connection = rusqlite::Connection::open(&path).unwrap();

    let version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();

    assert_eq!(version, 6);
}

#[test]
fn extends_preview_across_shuffle_cycle_boundary() {
    let mut database = database();

    let first = completed_library_recording(&mut database);

    database.record_playback(first).unwrap();

    let cycle = database.current_shuffle_cycle().unwrap();

    let upcoming = community_radio::library::Library::upcoming(&database, &[first], 10).unwrap();

    assert_eq!(upcoming, vec![first]);

    assert_eq!(database.current_shuffle_cycle().unwrap(), cycle);
}

#[test]
fn rejects_evicted_library_recording() {
    let mut database = database();
    let id = playing_request(&mut database);

    assert!(database.finish_playback(id, PlaybackOutcome::Played).unwrap());

    let cache_id = database.recording_cache_id(id).unwrap().unwrap();

    assert!(database.clear_recording_cache(id, cache_id).unwrap());

    assert!(!database.claim_library_track(id).unwrap());
    assert!(database.current_track().unwrap().is_none());

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "played");
}

#[test]
fn rejects_library_claim_after_cache_removal_by_another_connection() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut playback = Database::open(&path).unwrap();
    let administrator = Database::open(&path).unwrap();

    let id = playing_request(&mut playback);

    assert!(playback.finish_playback(id, PlaybackOutcome::Played).unwrap());

    let cache_id = playback.recording_cache_id(id).unwrap().unwrap();

    assert!(administrator.clear_recording_cache(id, cache_id).unwrap());

    assert!(!playback.claim_library_track(id).unwrap());
    assert!(playback.current_track().unwrap().is_none());
}

#[test]
fn protects_claimed_library_recording_from_cache_removal() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut playback = Database::open(&path).unwrap();
    let administrator = Database::open(&path).unwrap();

    let id = playing_request(&mut playback);

    assert!(playback.finish_playback(id, PlaybackOutcome::Played).unwrap());

    let cache_id = playback.recording_cache_id(id).unwrap().unwrap();

    assert!(playback.claim_library_track(id).unwrap());

    assert!(!administrator.clear_recording_cache(id, cache_id).unwrap());

    assert_eq!(playback.recording_cache_id(id).unwrap(), Some(cache_id));
    assert_eq!(playback.current_track().unwrap().unwrap().request_id, id);
}

#[test]
fn rejects_handover_into_evicted_recording() {
    let mut database = database();

    let next = playing_request(&mut database);

    assert!(database.finish_playback(next, PlaybackOutcome::Played).unwrap());

    let cache_id = database.recording_cache_id(next).unwrap().unwrap();

    assert!(database.clear_recording_cache(next, cache_id).unwrap());

    let current =
        database.insert_request("https://example.org/another-track", "alice", 2000).unwrap();

    let metadata =
        TrackMetadata::new("test".into(), "track-2".into(), "Another Track".into(), None, 180)
            .unwrap();

    assert_eq!(database.claim_pending_request().unwrap().unwrap().id, current);
    assert!(database.complete_resolution(current, &metadata, 2001).unwrap());
    assert!(database.set_recording_cache(current, current).unwrap());
    assert!(database.complete_preparation(current).unwrap());

    assert_eq!(database.claim_ready_request().unwrap().unwrap().id, current);

    assert!(!database.handover_playback(current, next).unwrap());

    assert_eq!(database.current_track().unwrap().unwrap().request_id, current);
    assert_eq!(database.get_request(current).unwrap().unwrap().status, "playing");
    assert_eq!(database.get_request(next).unwrap().unwrap().status, "played");
}

#[test]
fn reconciliation_removes_interrupted_preparation_files() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

    database.claim_pending_request().unwrap().unwrap();

    assert!(database.complete_resolution(id, &metadata(), 1001).unwrap());

    let source = cache.source_path(id).unwrap();
    let partial = cache.partial_path(id).unwrap();

    fs::write(&source, b"unfinished download").unwrap();
    fs::write(&partial, b"unfinished encoding").unwrap();

    drop(database);

    let database = Database::open(&path).unwrap();

    community_radio::library::Library::reconcile(&database, &cache).unwrap();

    assert!(!source.exists());
    assert!(!partial.exists());
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "resolved");
    assert_eq!(cache.used_bytes().unwrap(), 0);

    community_radio::library::Library::reconcile(&database, &cache).unwrap();

    assert_eq!(database.next_resolved_request().unwrap().unwrap().id, id);
}

#[test]
fn reconciliation_preserves_unrelated_preparation_files() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let id = ready_request(&mut database);

    let source = cache.source_path(id).unwrap();
    let partial = cache.partial_path(id).unwrap();
    let audio = cache.track_path(id).unwrap();

    fs::write(&source, b"existing source").unwrap();
    fs::write(&partial, b"existing partial").unwrap();
    fs::write(&audio, b"existing recording").unwrap();

    community_radio::library::Library::reconcile(&database, &cache).unwrap();

    assert_eq!(fs::read(&source).unwrap(), b"existing source");
    assert_eq!(fs::read(&partial).unwrap(), b"existing partial");
    assert_eq!(fs::read(&audio).unwrap(), b"existing recording");
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "ready");
}

#[test]
fn reconciliation_rejects_symlink_preparation_files() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let cache = AudioCache::open(&directory.path.join("cache"), 1024 * 1024).unwrap();

    let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

    database.claim_pending_request().unwrap().unwrap();

    assert!(database.complete_resolution(id, &metadata(), 1001).unwrap());

    let target = directory.path.join("preserved-file");
    let source = cache.source_path(id).unwrap();

    fs::write(&target, b"preserve this file").unwrap();

    std::os::unix::fs::symlink(&target, &source).unwrap();

    assert!(community_radio::library::Library::reconcile(&database, &cache).is_err());

    assert!(source.is_symlink());
    assert_eq!(fs::read(&target).unwrap(), b"preserve this file");
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "resolved");
}
