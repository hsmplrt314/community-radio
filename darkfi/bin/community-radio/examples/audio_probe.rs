use std::{fs, path::Path};

use community_radio::{
    cache::{AudioCache, DEFAULT_CACHE_CAPACITY},
    extractor::Extractor,
    prepare::AudioPreparer,
    process::ProcessRunner,
    redirect::RedirectResolver,
    resolver::Resolver,
    sandbox::Sandbox,
    source::SourcePolicy,
    ytdlp::YtDlp,
};
use tracing::{error, info};

const CERTIFICATE_BUNDLE: &str = "/etc/ssl/cert.pem";
const CACHE_DIRECTORY: &str = "data/preparation-test-cache";
const REQUEST_ID: i64 = 1;

fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    if let Err(err) = run() {
        error!("{err}");
        std::process::exit(1);
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    let url = std::env::args().nth(1).ok_or("An authorized test audio URL is required")?;

    let policy = SourcePolicy::new(vec![
        "www.youtube.com".into(),
        "youtube.com".into(),
        "youtu.be".into(),
        "soundcloud.com".into(),
        "www.soundcloud.com".into(),
        "on.soundcloud.com".into(),
    ]);

    let source = policy.validate(&url)?;

    let certificate_bundle = Path::new(CERTIFICATE_BUNDLE);

    let source = RedirectResolver::new(certificate_bundle).resolve(&source, &policy)?;

    let extractor = Extractor::new(
        YtDlp::default(),
        Sandbox::online(ProcessRunner::default(), certificate_bundle),
    );

    info!("Resolving source");

    let metadata = extractor.resolve(&source)?;

    info!(title = metadata.title(), duration = metadata.duration(), "Source resolved");

    fs::create_dir_all("data")?;

    let cache = AudioCache::open(Path::new(CACHE_DIRECTORY), DEFAULT_CACHE_CAPACITY)?;

    let preparer = AudioPreparer::new(certificate_bundle);

    info!(request_id = REQUEST_ID, "Preparing audio");

    let prepared = preparer.prepare(&cache, REQUEST_ID, &source, &metadata)?;

    info!(
        request_id = REQUEST_ID,
        path = %prepared.path.display(),
        duration = prepared.metadata.duration,
        size = prepared.metadata.size,
        cache_used = cache.used_bytes()?,
        "Audio preparation complete"
    );

    Ok(())
}
