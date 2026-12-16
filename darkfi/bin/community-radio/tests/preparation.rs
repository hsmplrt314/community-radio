use community_radio::{database::Database, resolver::TrackMetadata};

fn metadata() -> TrackMetadata {
    TrackMetadata::new("test".into(), "track-1".into(), "Example Track".into(), None, 240).unwrap()
}

fn resolved_request(database: &mut Database) -> i64 {
    let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

    database.claim_pending_request().unwrap();

    assert!(database.complete_resolution(id, &metadata(), 1001).unwrap());

    id
}

#[test]
fn selects_resolved_request() {
    let mut database = Database::open_in_memory().unwrap();
    let id = resolved_request(&mut database);

    let request = database.next_resolved_request().unwrap().unwrap();

    assert_eq!(request.id, id);
    assert_eq!(request.status, "resolved");
}

#[test]
fn selects_resolved_requests_in_order() {
    let mut database = Database::open_in_memory().unwrap();

    let first = resolved_request(&mut database);
    let second = resolved_request(&mut database);

    assert_eq!(database.next_resolved_request().unwrap().unwrap().id, first);

    database.complete_preparation(first).unwrap();

    assert_eq!(database.next_resolved_request().unwrap().unwrap().id, second);
}

#[test]
fn transitions_resolved_request_to_ready() {
    let mut database = Database::open_in_memory().unwrap();
    let id = resolved_request(&mut database);

    assert!(database.complete_preparation(id).unwrap());
    assert_eq!(database.get_request(id).unwrap().unwrap().status, "ready");
    assert_eq!(database.ready_count().unwrap(), 1);
    assert!(database.next_resolved_request().unwrap().is_none());
}

#[test]
fn rejects_preparation_of_pending_request() {
    let database = Database::open_in_memory().unwrap();

    let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

    assert!(!database.complete_preparation(id).unwrap());
    assert_eq!(database.ready_count().unwrap(), 0);
}

#[test]
fn rejects_repeated_preparation() {
    let mut database = Database::open_in_memory().unwrap();
    let id = resolved_request(&mut database);

    assert!(database.complete_preparation(id).unwrap());
    assert!(!database.complete_preparation(id).unwrap());
}

#[test]
fn records_preparation_failure() {
    let mut database = Database::open_in_memory().unwrap();
    let id = resolved_request(&mut database);

    assert!(database.fail_preparation(id, "Download failed").unwrap());

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "failed");

    assert!(database.next_resolved_request().unwrap().is_none());
    assert_eq!(database.ready_count().unwrap(), 0);
}

#[test]
fn preserves_metadata_after_preparation() {
    let mut database = Database::open_in_memory().unwrap();
    let id = resolved_request(&mut database);

    database.complete_preparation(id).unwrap();

    let resolved = database.get_resolved_request(id).unwrap().unwrap();

    assert_eq!(resolved.metadata, metadata());
}

#[test]
fn counts_ready_requests() {
    let mut database = Database::open_in_memory().unwrap();

    assert_eq!(database.ready_count().unwrap(), 0);

    for _ in 0..2 {
        let id = resolved_request(&mut database);

        database.complete_preparation(id).unwrap();
    }

    assert_eq!(database.ready_count().unwrap(), 2);
}

#[test]
fn lists_active_requests_across_states() {
    let mut database = Database::open_in_memory().unwrap();

    let ready = resolved_request(&mut database);
    database.complete_preparation(ready).unwrap();

    let resolved = resolved_request(&mut database);

    let pending = database.insert_request("https://example.org/pending", "bob", 1002).unwrap();

    let requests = database.active_requests(10).unwrap();

    assert_eq!(requests.len(), 3);
    assert_eq!(requests[0].id, ready);
    assert_eq!(requests[0].status, "ready");
    assert_eq!(requests[1].id, resolved);
    assert_eq!(requests[1].status, "resolved");
    assert_eq!(requests[2].id, pending);
    assert_eq!(requests[2].status, "pending");
}

#[test]
fn excludes_failed_requests_from_active_queue() {
    let mut database = Database::open_in_memory().unwrap();
    let id = resolved_request(&mut database);

    database.fail_preparation(id, "Unavailable").unwrap();

    assert!(database.active_requests(10).unwrap().is_empty());
}

#[test]
fn repeated_requests_share_recording_identity() {
    let mut database = Database::open_in_memory().unwrap();

    let first = resolved_request(&mut database);
    let second = resolved_request(&mut database);

    assert_ne!(first, second);

    let recording = database.recording_id(first).unwrap();

    assert!(recording.is_some());
    assert_eq!(recording, database.recording_id(second).unwrap());
}

#[test]
fn repeated_request_reuses_canonical_cache() {
    let mut database = Database::open_in_memory().unwrap();

    let first = resolved_request(&mut database);

    assert!(database.complete_cached_preparation(first, first).unwrap());

    let second = resolved_request(&mut database);

    assert_eq!(database.recording_cache_id(second).unwrap(), Some(first));

    assert!(database.reuse_cached_preparation(second, first).unwrap());

    assert_eq!(database.ready_count().unwrap(), 2);
}

#[test]
fn protects_cache_needed_by_resolved_request() {
    let mut database = Database::open_in_memory().unwrap();

    let id = resolved_request(&mut database);

    assert!(database.set_recording_cache(id, id).unwrap());

    assert!(!database.clear_recording_cache(id, id).unwrap());

    assert_eq!(database.recording_cache_id(id).unwrap(), Some(id));
}

#[test]
fn rejects_reuse_after_cache_invalidation() {
    let mut database = Database::open_in_memory().unwrap();

    let id = resolved_request(&mut database);

    assert!(database.set_recording_cache(id, id).unwrap());

    database.invalidate_recording_cache(id).unwrap();

    assert!(!database.reuse_cached_preparation(id, id).unwrap());

    assert_eq!(database.recording_cache_id(id).unwrap(), None);
    assert_eq!(database.ready_count().unwrap(), 0);
}

#[test]
fn repeated_requests_share_playback_history() {
    let mut database = Database::open_in_memory().unwrap();

    let first = resolved_request(&mut database);
    let second = resolved_request(&mut database);

    database.record_playback(first).unwrap();

    let sequence = database.recording_last_played(first).unwrap();

    assert!(sequence > 0);
    assert_eq!(database.recording_last_played(second).unwrap(), sequence);
}

#[test]
fn preserves_shuffle_cycle_for_repeated_requests() {
    let mut database = Database::open_in_memory().unwrap();

    let first = resolved_request(&mut database);
    let second = resolved_request(&mut database);

    database.record_playback(first).unwrap();

    assert_eq!(
        database.recording_shuffle_cycle(first).unwrap(),
        database.recording_shuffle_cycle(second).unwrap()
    );

    assert_eq!(database.current_shuffle_cycle().unwrap(), 1);

    database.advance_shuffle_cycle().unwrap();

    assert_eq!(database.current_shuffle_cycle().unwrap(), 2);
}

#[test]
fn invalidated_cache_remains_initialized() {
    let mut database = Database::open_in_memory().unwrap();

    let id = resolved_request(&mut database);

    assert!(!database.recording_cache_initialized(id).unwrap());

    assert!(database.set_recording_cache(id, id).unwrap());

    database.invalidate_recording_cache(id).unwrap();

    assert!(database.recording_cache_initialized(id).unwrap());
    assert_eq!(database.recording_cache_id(id).unwrap(), None);
}

#[test]
fn invalidation_requeues_all_shared_ready_requests() {
    let mut database = Database::open_in_memory().unwrap();

    let first = resolved_request(&mut database);
    let second = resolved_request(&mut database);

    assert!(database.complete_cached_preparation(first, first).unwrap());
    assert!(database.reuse_cached_preparation(second, first).unwrap());

    assert_eq!(database.ready_count().unwrap(), 2);

    database.invalidate_recording_cache(first).unwrap();

    assert_eq!(database.ready_count().unwrap(), 0);

    for id in [first, second] {
        assert_eq!(database.recording_cache_id(id).unwrap(), None);

        assert_eq!(database.get_request(id).unwrap().unwrap().status, "resolved");
    }
}
