use std::path::PathBuf;

use community_radio::{
    cache::{AudioCache, DEFAULT_CACHE_CAPACITY},
    database::Database,
    library::Library,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt().with_target(false).init();

    let directory =
        PathBuf::from(std::env::args_os().nth(1).ok_or("Missing directory")?).canonicalize()?;

    if directory.starts_with("/var/lib") {
        return Err("Refusing to test production storage".into())
    }

    let database_path = directory.join("radio.sqlite3");
    let cache_path = directory.join("cache");

    let mut database = Database::open(&database_path)?;
    let cache = AudioCache::open(&cache_path, DEFAULT_CACHE_CAPACITY)?;

    database.recover_interrupted_playback()?;

    println!("\n========== CACHE BEFORE ==========");
    println!("Bytes: {}", cache.used_bytes()?);

    Library::reconcile(&database, &cache)?;

    println!("\n========== CACHE AFTER ==========");
    println!("Bytes: {}", cache.used_bytes()?);

    let candidates = Library::available(&database, &cache_path)?;

    if candidates.is_empty() {
        return Err("No cached recordings available after reconciliation".into())
    }

    println!("\n========== UNIQUE LIBRARY ==========");
    println!("Available recordings: {}", candidates.len());

    for &id in &candidates {
        println!(
            "Request: {id}, recording: {:?}, cache: {:?}",
            database.recording_id(id)?,
            database.recording_cache_id(id)?,
        );
    }

    println!("\n========== PERSISTENT SHUFFLE ==========");

    let mut previous = None;

    for cycle in 1..=2 {
        let mut seen = std::collections::HashSet::new();

        println!("\nCycle {cycle}");

        for position in 0..candidates.len() {
            let database = Database::open(&database_path)?;

            let id = Library::select_persistent(&database, &candidates)?
                .ok_or("Missing shuffle candidate")?;

            let recording = database.recording_id(id)?.ok_or("Missing recording identity")?;

            if candidates.len() > 1 && previous == Some(recording) {
                return Err("Consecutive recording repeated".into())
            }

            if !seen.insert(recording) {
                return Err("Recording repeated within shuffle cycle".into())
            }

            database.record_playback(id)?;

            previous = Some(recording);

            println!("{}. Request: {id}, recording: {recording}", position + 1);
        }

        println!("Cycle {cycle}: {} unique recordings", seen.len());
    }

    Ok(())
}
