use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

use community_radio::database::{Admission, Database, TrackRequest};

static NEXT_TEST_ID: AtomicU64 = AtomicU64::new(0);

struct TestDirectory {
    path: PathBuf,
}

impl TestDirectory {
    fn new() -> Self {
        loop {
            let id = NEXT_TEST_ID.fetch_add(1, Ordering::Relaxed);

            let path = std::env::temp_dir()
                .join(format!("community-radio-test-{}-{id}", std::process::id()));

            match fs::create_dir(&path) {
                Ok(()) => return Self { path },
                Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => continue,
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

#[test]
fn refuses_second_station_before_database_recovery() {
    let directory = TestDirectory::new();
    let storage = directory.path.join("data");
    let database_path = storage.join("radio.sqlite3");
    let config_path = directory.path.join("station.toml");

    fs::create_dir(&storage).unwrap();

    fs::write(&config_path, include_str!("../community_radio_config.toml")).unwrap();

    let database = Database::open(&database_path).unwrap();

    let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

    drop(database);

    let mut database = Database::open(&database_path).unwrap();

    let request = database.claim_pending_request().unwrap().unwrap();

    assert_eq!(request.id, id);
    assert_eq!(request.status, "resolving");

    drop(database);

    let lock = fs::File::open(&storage).unwrap();

    lock.try_lock().unwrap();

    // Prevent broadcasting even if startup protection regresses.
    fs::write(directory.path.join("cache"), b"invalid cache directory").unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_community-radio"))
        .current_dir(&directory.path)
        .arg(&config_path)
        .output()
        .unwrap();

    assert!(!output.status.success());

    let diagnostics = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );

    assert!(
        diagnostics.contains("Another Community Radio instance"),
        "Unexpected startup failure: {diagnostics}"
    );

    let database = Database::open(&database_path).unwrap();

    assert_eq!(database.get_request(id).unwrap().unwrap().status, "resolving");

    drop(database);
    drop(lock);

    let replacement = fs::File::open(&storage).unwrap();

    replacement.try_lock().unwrap();
}

#[test]
fn creates_database_on_disk() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    assert!(!path.exists());

    let database = Database::open(&path).unwrap();

    assert!(path.is_file());
    assert!(database.pending_requests(10).unwrap().is_empty());
}

#[test]
fn preserves_request_after_reopening() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let id = {
        let database = Database::open(&path).unwrap();

        database.insert_request("https://example.org/track", "alice", 1000).unwrap()
    };

    let database = Database::open(&path).unwrap();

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
fn preserves_queue_order_after_reopening() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let (first, second) = {
        let database = Database::open(&path).unwrap();

        let first = database.insert_request("https://example.org/first", "alice", 1000).unwrap();

        let second = database.insert_request("https://example.org/second", "bob", 1001).unwrap();

        (first, second)
    };

    let database = Database::open(&path).unwrap();
    let requests = database.pending_requests(10).unwrap();

    assert_eq!(requests.len(), 2);
    assert_eq!(requests[0].id, first);
    assert_eq!(requests[1].id, second);
}

#[test]
fn continues_request_ids_after_reopening() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let first = {
        let database = Database::open(&path).unwrap();

        database.insert_request("https://example.org/first", "alice", 1000).unwrap()
    };

    let database = Database::open(&path).unwrap();

    let second = database.insert_request("https://example.org/second", "bob", 1001).unwrap();

    assert!(second > first);
    assert_eq!(database.pending_requests(10).unwrap().len(), 2);
}

#[test]
fn preserves_valid_requests_after_failed_insertion() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let id = {
        let database = Database::open(&path).unwrap();

        let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

        assert!(database.insert_request("", "bob", 1001).is_err());

        id
    };

    let database = Database::open(&path).unwrap();
    let requests = database.pending_requests(10).unwrap();

    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].id, id);
}

#[test]
fn preserves_schema_across_repeated_opens() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    {
        let database = Database::open(&path).unwrap();

        database.insert_request("https://example.org/track", "alice", 1000).unwrap();
    }

    for _ in 0..5 {
        let database = Database::open(&path).unwrap();

        assert_eq!(database.pending_requests(10).unwrap().len(), 1);
    }
}

#[test]
fn preserves_duplicate_detection_after_reopening() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    {
        let mut database = Database::open(&path).unwrap();

        assert_eq!(
            database.admit_request("https://example.org/track", "alice", 1000, 100).unwrap(),
            Admission::Accepted(1)
        );
    }

    let mut database = Database::open(&path).unwrap();

    assert_eq!(
        database.admit_request("https://example.org/track", "bob", 1001, 100).unwrap(),
        Admission::Duplicate(1)
    );

    assert_eq!(database.pending_requests(10).unwrap().len(), 1);
}

#[test]
fn enforces_capacity_across_connections() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut first = Database::open(&path).unwrap();
    let mut second = Database::open(&path).unwrap();

    assert_eq!(
        first.admit_request("https://example.org/first", "alice", 1000, 1).unwrap(),
        Admission::Accepted(1)
    );

    assert_eq!(
        second.admit_request("https://example.org/second", "bob", 1001, 1).unwrap(),
        Admission::QueueFull
    );
}

fn create_v1_database(path: &std::path::Path) {
    let connection = rusqlite::Connection::open(path).unwrap();

    connection
        .execute_batch(
            "CREATE TABLE requests (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                url TEXT NOT NULL CHECK(length(url) > 0),
                requested_by TEXT NOT NULL CHECK(length(requested_by) > 0),
                requested_at INTEGER NOT NULL CHECK(requested_at >= 0),
                status TEXT NOT NULL DEFAULT 'pending'
                    CHECK(status IN (
                        'pending',
                        'resolving',
                        'ready',
                        'playing',
                        'played',
                        'failed',
                        'skipped'
                    ))
             );

             CREATE INDEX requests_status_id
                 ON requests(status, id);

             INSERT INTO requests (url, requested_by, requested_at)
             VALUES ('https://example.org/track', 'alice', 1000);

             PRAGMA user_version = 1;",
        )
        .unwrap();
}

#[test]
fn migrates_v1_database_without_losing_requests() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    create_v1_database(&path);

    let database = Database::open(&path).unwrap();

    assert_eq!(
        database.get_request(1).unwrap(),
        Some(TrackRequest {
            id: 1,
            url: "https://example.org/track".into(),
            requested_by: "alice".into(),
            requested_at: 1000,
            status: "pending".into(),
        })
    );

    let connection = rusqlite::Connection::open(&path).unwrap();

    let version: i64 =
        connection.pragma_query_value(None, "user_version", |row| row.get(0)).unwrap();

    assert_eq!(version, 6);
}

#[test]
fn migration_preserves_autoincrement_sequence() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    create_v1_database(&path);

    {
        let connection = rusqlite::Connection::open(&path).unwrap();

        connection
            .execute_batch(
                "INSERT INTO requests (id, url, requested_by, requested_at)
                 VALUES (100, 'https://example.org/old', 'alice', 1000);

                 DELETE FROM requests WHERE id = 100;",
            )
            .unwrap();
    }

    let database = Database::open(&path).unwrap();

    let id = database.insert_request("https://example.org/new", "bob", 1001).unwrap();

    assert_eq!(id, 101);
}

#[test]
fn migration_supports_metadata_persistence() {
    use community_radio::resolver::TrackMetadata;

    let directory = TestDirectory::new();
    let path = directory.database_path();

    create_v1_database(&path);

    let metadata =
        TrackMetadata::new("test".into(), "track-1".into(), "Example Track".into(), None, 7200)
            .unwrap();

    {
        let mut database = Database::open(&path).unwrap();

        database.claim_pending_request().unwrap();

        assert!(database.complete_resolution(1, &metadata, 1001).unwrap());
    }

    let database = Database::open(&path).unwrap();
    let resolved = database.get_resolved_request(1).unwrap().unwrap();

    assert_eq!(resolved.metadata, metadata);
    assert_eq!(resolved.resolved_at, 1001);
    assert_eq!(database.get_request(1).unwrap().unwrap().status, "resolved");
}

#[test]
fn prevents_duplicate_claims_across_connections() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut first = Database::open(&path).unwrap();
    let mut second = Database::open(&path).unwrap();

    first.insert_request("https://example.org/track", "alice", 1000).unwrap();

    assert!(first.claim_pending_request().unwrap().is_some());
    assert!(second.claim_pending_request().unwrap().is_none());
}

#[test]
fn empty_queue_does_not_require_writer_lock() {
    let directory = TestDirectory::new();
    let path = directory.database_path();

    let mut database = Database::open(&path).unwrap();
    let mut writer = rusqlite::Connection::open(&path).unwrap();

    let transaction =
        writer.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).unwrap();

    assert!(database.claim_pending_request().unwrap().is_none());

    transaction.rollback().unwrap();

    let id = database.insert_request("https://example.org/track", "alice", 1000).unwrap();

    let request = database.claim_pending_request().unwrap().unwrap();

    assert_eq!(request.id, id);
    assert_eq!(request.status, "resolving");
    assert!(database.claim_pending_request().unwrap().is_none());
}
