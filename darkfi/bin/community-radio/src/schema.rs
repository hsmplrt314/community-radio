use rusqlite::{Connection, TransactionBehavior};

pub(crate) const SCHEMA_VERSION: i64 = 6;

const CREATE_REQUESTS: &str = "
    CREATE TABLE requests (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        url TEXT NOT NULL CHECK(length(url) > 0),
        requested_by TEXT NOT NULL CHECK(length(requested_by) > 0),
        requested_at INTEGER NOT NULL CHECK(requested_at >= 0),
        status TEXT NOT NULL DEFAULT 'pending'
            CHECK(status IN (
                'pending',
                'resolving',
                'resolved',
                'ready',
                'playing',
                'played',
                'failed',
                'skipped'
            )),
        provider TEXT,
        source_id TEXT,
        title TEXT,
        artist TEXT,
        duration INTEGER CHECK(duration > 0),
        resolved_at INTEGER CHECK(resolved_at >= 0),
        failure_reason TEXT
    );

    CREATE INDEX requests_status_id
        ON requests(status, id);
";

const CREATE_VOTES: &str = "
    CREATE TABLE votes (
        request_id INTEGER NOT NULL
            REFERENCES requests(id) ON DELETE CASCADE,
        voter TEXT NOT NULL COLLATE NOCASE
            CHECK(length(voter) > 0),
        PRIMARY KEY (request_id, voter)
    );
";

const CREATE_PLAYBACK: &str = "
    CREATE UNIQUE INDEX requests_single_playing
        ON requests(status)
        WHERE status = 'playing';

    CREATE TABLE skip_votes (
        request_id INTEGER NOT NULL
            REFERENCES requests(id) ON DELETE CASCADE,
        voter TEXT NOT NULL COLLATE NOCASE
            CHECK(length(voter) > 0),
        PRIMARY KEY (request_id, voter)
    );
";

const CREATE_RECORDINGS: &str = "
    CREATE TABLE shuffle_state (
        id INTEGER PRIMARY KEY CHECK (id = 1),
        cycle INTEGER NOT NULL DEFAULT 1
    );

    INSERT INTO shuffle_state (id, cycle) VALUES (1, 1);

    CREATE TABLE recordings (
        id INTEGER PRIMARY KEY AUTOINCREMENT,
        provider TEXT NOT NULL,
        source_id TEXT NOT NULL,
        cache_id INTEGER UNIQUE,
        last_played INTEGER NOT NULL DEFAULT 0,
        cache_initialized INTEGER NOT NULL DEFAULT 0,
        shuffle_cycle INTEGER NOT NULL DEFAULT 0,
        UNIQUE(provider, source_id)
    );

    ALTER TABLE requests
        ADD COLUMN recording_id INTEGER REFERENCES recordings(id);

    INSERT INTO recordings (provider, source_id)
        SELECT DISTINCT provider, source_id
        FROM requests
        WHERE provider IS NOT NULL
          AND source_id IS NOT NULL
          AND resolved_at IS NOT NULL;

    UPDATE requests
    SET recording_id = (
        SELECT recordings.id
        FROM recordings
        WHERE recordings.provider = requests.provider
          AND recordings.source_id = requests.source_id
    )
    WHERE resolved_at IS NOT NULL;

    CREATE INDEX requests_recording_id
        ON requests(recording_id);
";

const CREATE_RECORDING_VOTES: &str = "
    CREATE TABLE recording_votes (
        recording_id INTEGER NOT NULL
            REFERENCES recordings(id) ON DELETE CASCADE,
        voter TEXT NOT NULL COLLATE NOCASE
            CHECK(length(voter) > 0),
        PRIMARY KEY (recording_id, voter)
    );
";

pub(crate) fn initialize(connection: &mut Connection) -> rusqlite::Result<()> {
    let transaction = connection.transaction_with_behavior(TransactionBehavior::Immediate)?;

    let version: i64 = transaction.pragma_query_value(None, "user_version", |row| row.get(0))?;

    match version {
        0 => {
            transaction.execute_batch(CREATE_REQUESTS)?;
        }

        1 => {
            transaction.execute_batch(
                "CREATE TEMP TABLE request_sequence_backup AS
                    SELECT seq FROM sqlite_sequence WHERE name = 'requests';

                DROP INDEX requests_status_id;
                ALTER TABLE requests RENAME TO requests_v1;",
            )?;

            transaction.execute_batch(CREATE_REQUESTS)?;

            transaction.execute_batch(
                "INSERT INTO requests (
                    id, url, requested_by, requested_at, status
                )
                SELECT id, url, requested_by, requested_at, status
                FROM requests_v1;

                DROP TABLE requests_v1;

                INSERT INTO sqlite_sequence (name, seq)
                SELECT 'requests', seq FROM request_sequence_backup
                WHERE NOT EXISTS (
                    SELECT 1 FROM sqlite_sequence WHERE name = 'requests'
                );

                UPDATE sqlite_sequence
                SET seq = MAX(
                    seq,
                    COALESCE((SELECT seq FROM request_sequence_backup), 0)
                )
                WHERE name = 'requests';

                DROP TABLE request_sequence_backup;",
            )?;
        }

        2 | 3 | 4 | 5 | SCHEMA_VERSION => {}

        _ => return Err(rusqlite::Error::InvalidQuery),
    }

    if version < 3 {
        transaction.execute_batch(CREATE_VOTES)?;
    }

    if version < 4 {
        transaction.execute_batch(CREATE_PLAYBACK)?;
    }

    if version < 5 {
        transaction.execute_batch(CREATE_RECORDINGS)?;
    }

    if version < 6 {
        transaction.execute_batch(CREATE_RECORDING_VOTES)?;
    }

    transaction.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    transaction.commit()?;

    Ok(())
}
