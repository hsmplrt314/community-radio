use std::{fs, path::PathBuf};

use community_radio::{
    cache::{AudioCache, DEFAULT_CACHE_CAPACITY},
    database::Database,
    resolver::TrackMetadata,
};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let directory = PathBuf::from(std::env::args_os().nth(1).ok_or("Missing fixture directory")?)
        .canonicalize()?;

    if !directory.starts_with(std::env::temp_dir().canonicalize()?) {
        return Err("Fixture directory must be temporary".into())
    }

    let database_path = directory.join("radio.sqlite3");

    if database_path.exists() {
        return Err("Fixture database already exists".into())
    }

    let mut database = Database::open(&database_path)?;

    let cache = AudioCache::open(&directory.join("cache"), DEFAULT_CACHE_CAPACITY)?;

    for index in 1..=2 {
        let source = directory.join(format!("tone-{index}.ogg"));

        let metadata = TrackMetadata::new(
            "test".into(),
            format!("tone-{index}"),
            format!("Synthetic recording {index}"),
            None,
            60,
        )?;

        let id = database.insert_request(
            &format!("https://example.org/tone-{index}"),
            "fixture",
            1000 + index,
        )?;

        let claimed = database.claim_pending_request()?.ok_or("Missing pending request")?;

        assert_eq!(claimed.id, id);

        assert!(database.complete_resolution(id, &metadata, 1001 + index,)?);

        fs::copy(&source, cache.partial_path(id)?)?;

        cache.commit(id)?;

        assert!(database.complete_cached_preparation(id, id)?);

        println!("Prepared fixture: #{id}, {}", metadata.title());
    }

    println!("Ready recordings: {}", database.ready_count()?);

    Ok(())
}
