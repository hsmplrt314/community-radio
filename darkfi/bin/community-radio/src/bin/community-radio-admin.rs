use std::{
    fs,
    io::{self, Write},
    path::Path,
};

use community_radio::admin;

use rusqlite::{params, Connection, OpenFlags};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

fn list(connection: &Connection, query: &str) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT q.id, r.id, r.cache_id, q.title, q.artist, q.duration
         FROM recordings AS r
         JOIN requests AS q ON q.id = (
             SELECT MAX(id) FROM requests
             WHERE recording_id = r.id
             AND resolved_at IS NOT NULL
         )
         WHERE r.cache_id IS NOT NULL
         AND (
             instr(lower(COALESCE(q.title, '')), lower(?1)) > 0
             OR instr(lower(COALESCE(q.artist, '')), lower(?1)) > 0
         )
         ORDER BY q.id DESC",
    )?;

    let mut rows = statement.query(params![query])?;
    let mut count = 0usize;

    println!("{:<8} {:<8} {:<8} TITLE", "REQUEST", "CACHE", "SECONDS");

    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let cache_id: i64 = row.get(2)?;
        let title: Option<String> = row.get(3)?;
        let duration: Option<i64> = row.get(5)?;

        println!(
            "{:<8} {:<8} {:<8} {}",
            id,
            cache_id,
            duration.unwrap_or(0),
            title.as_deref().unwrap_or("Unknown")
        );

        count += 1;
    }

    println!("\nRecordings: {count}");

    Ok(())
}

fn inspect(connection: &Connection, id: i64) -> Result<()> {
    let mut statement = connection.prepare(
        "SELECT r.id, r.cache_id, r.provider, r.source_id,
                q.title, q.artist, q.duration
         FROM requests AS q
         JOIN recordings AS r ON r.id = q.recording_id
         WHERE q.id = ?1",
    )?;

    let mut rows = statement.query(params![id])?;

    let Some(row) = rows.next()? else { return Err("Recording not found".into()) };

    let recording_id: i64 = row.get(0)?;
    let cache_id: Option<i64> = row.get(1)?;
    let provider: String = row.get(2)?;
    let source_id: String = row.get(3)?;
    let title: Option<String> = row.get(4)?;
    let artist: Option<String> = row.get(5)?;
    let duration: Option<i64> = row.get(6)?;

    println!("Request:   {id}");
    println!("Recording: {recording_id}");
    println!("Cache:     {cache_id:?}");
    println!("Provider:  {provider}");
    println!("Source:    {source_id}");
    println!("Title:     {}", title.as_deref().unwrap_or("Unknown"));
    println!("Artist:    {}", artist.as_deref().unwrap_or("Unknown"));
    println!("Duration:  {} seconds", duration.unwrap_or(0));

    let mut statement = connection.prepare(
        "SELECT id, status
         FROM requests
         WHERE recording_id = ?1
         ORDER BY id",
    )?;

    let mut rows = statement.query(params![recording_id])?;

    println!("\nAssociated requests:");

    while let Some(row) = rows.next()? {
        let id: i64 = row.get(0)?;
        let status: String = row.get(1)?;

        println!("  #{id}: {status}");
    }

    Ok(())
}

fn stats(connection: &Connection, cache_path: &Path) -> Result<()> {
    let recordings: i64 =
        connection.query_row("SELECT COUNT(*) FROM recordings", [], |row| row.get(0))?;

    let cached: i64 = connection.query_row(
        "SELECT COUNT(*) FROM recordings WHERE cache_id IS NOT NULL",
        [],
        |row| row.get(0),
    )?;

    let requests: i64 =
        connection.query_row("SELECT COUNT(*) FROM requests", [], |row| row.get(0))?;

    let mut bytes = 0u64;

    for entry in fs::read_dir(cache_path)? {
        let metadata = fs::symlink_metadata(entry?.path())?;

        if metadata.is_file() {
            bytes = bytes.checked_add(metadata.len()).ok_or("Cache size overflow")?;
        }
    }

    println!("Known recordings:  {recordings}");
    println!("Cached recordings: {cached}");
    println!("Total requests:    {requests}");
    println!("Cache bytes:       {bytes}");
    println!("Cache usage:       {:.2} GiB", bytes as f64 / 1073741824.0);

    Ok(())
}

fn remove(database_path: &Path, id: i64) -> Result<()> {
    print!("\nRemove cached recording for request #{id}? [y/N] ");
    io::stdout().flush()?;

    let mut answer = String::new();
    io::stdin().read_line(&mut answer)?;

    if !answer.trim().eq_ignore_ascii_case("y") {
        println!("Cancelled");

        return Ok(())
    }

    admin::remove(database_path, id)?;

    println!("Recording removed from cache");
    println!("Historical requests preserved");
    println!("Recording may be requested again");

    Ok(())
}

fn usage() {
    eprintln!(
        "Usage: community-radio-admin <data-directory> <command>\n\
         \n\
         Commands:\n\
         \x20 list\n\
         \x20 search <query>\n\
         \x20 inspect <request-id>\n\
         \x20 stats\n\
         \x20 remove <request-id>"
    );
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);

    let Some(directory) = args.next() else {
        usage();

        return Ok(())
    };

    let directory = Path::new(&directory).canonicalize()?;
    let database_path = directory.join("radio.sqlite3");
    let cache_path = directory.join("cache");

    let command = args.next().ok_or("Missing command")?;

    let connection = Connection::open_with_flags(&database_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;

    connection.busy_timeout(std::time::Duration::from_secs(5))?;

    match command.as_str() {
        "list" => list(&connection, "")?,

        "search" => {
            let query = args.next().ok_or("Missing search query")?;

            list(&connection, &query)?;
        }

        "inspect" => {
            let id = args.next().ok_or("Missing request ID")?.parse()?;

            inspect(&connection, id)?;
        }

        "stats" => stats(&connection, &cache_path)?,

        "remove" => {
            let id = args.next().ok_or("Missing request ID")?.parse()?;

            if args.next().is_some() {
                return Err("Unexpected arguments".into())
            }

            inspect(&connection, id)?;

            drop(connection);

            remove(&database_path, id)?;

            return Ok(())
        }

        _ => {
            usage();

            return Err("Unknown command".into())
        }
    }

    if args.next().is_some() {
        return Err("Unexpected arguments".into())
    }

    Ok(())
}
