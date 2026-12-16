use std::{
    fs,
    path::Path,
    thread,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use community_radio::{
    background::BackgroundWorker, database::Database, extractor::Extractor, process::ProcessRunner,
    resolver::MetadataPolicy, sandbox::Sandbox, source::SourcePolicy, worker::ResolutionWorker,
    ytdlp::YtDlp,
};
use tracing::{error, info};

const CERTIFICATE_BUNDLE: &str = "/etc/ssl/cert.pem";
const SOURCE_URL: &str = "https://www.youtube.com/watch?v=EEd1tVAJFiU";
const DATABASE_PATH: &str = "data/resolver-test.sqlite3";
const WAIT_TIMEOUT: Duration = Duration::from_secs(75);
const POLL_INTERVAL: Duration = Duration::from_millis(250);

fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    if let Err(err) = run() {
        error!("{err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all("data")?;

    let path = Path::new(DATABASE_PATH);

    if path.exists() {
        return Err("Resolver test database already exists".into())
    }

    let policy = SourcePolicy::new(vec!["www.youtube.com".into()]);
    let source = policy.validate(SOURCE_URL)?;

    let database = Database::open(path)?;

    let timestamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_secs();

    let id =
        database.insert_request(source.as_str(), "resolver-probe", i64::try_from(timestamp)?)?;

    info!(request_id = id, "Request stored");

    let extractor = Extractor::new(
        YtDlp::default(),
        Sandbox::online(ProcessRunner::default(), Path::new(CERTIFICATE_BUNDLE)),
    );

    let worker = ResolutionWorker::new(
        Database::open(path)?,
        Box::new(extractor),
        policy,
        MetadataPolicy::default(),
    );

    let background = BackgroundWorker::start(worker)?;

    let result = wait_for_resolution(&database, id, &background);

    background.stop().map_err(|_| "Resolution worker panicked")??;

    result?;

    drop(database);

    let database = Database::open(path)?;

    let resolved = database
        .get_resolved_request(id)?
        .ok_or("Resolved metadata missing after reopening database")?;

    info!(
        request_id = resolved.request_id,
        provider = resolved.metadata.provider(),
        source_id = resolved.metadata.source_id(),
        title = resolved.metadata.title(),
        artist = resolved.metadata.artist().unwrap_or("Unknown"),
        duration = resolved.metadata.duration(),
        resolved_at = resolved.resolved_at,
        "Resolved metadata preserved"
    );

    Ok(())
}

fn wait_for_resolution(
    database: &Database,
    id: i64,
    background: &BackgroundWorker,
) -> Result<(), Box<dyn std::error::Error>> {
    let started = Instant::now();
    let mut previous_status = String::new();

    loop {
        let request = database.get_request(id)?.ok_or("Request missing from database")?;

        if request.status != previous_status {
            info!(request_id = id, status = request.status.as_str(), "Request state changed");

            previous_status = request.status.clone();
        }

        match request.status.as_str() {
            "resolved" => return Ok(()),
            "failed" => return Err("Source resolution failed".into()),
            "pending" | "resolving" => {}
            _ => return Err("Unexpected request state".into()),
        }

        if background.is_finished() {
            return Err("Resolution worker stopped unexpectedly".into())
        }

        if started.elapsed() >= WAIT_TIMEOUT {
            return Err("Resolution verification timed out".into())
        }

        thread::sleep(POLL_INTERVAL);
    }
}
