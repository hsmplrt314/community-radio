use std::{
    path::{Path, PathBuf},
    thread,
    time::Duration,
};

use community_radio::{
    broadcast,
    cache::{AudioCache, DEFAULT_CACHE_CAPACITY},
    commands::{Command, CommandError},
    controller::Controller,
    database::Database,
    extractor::Extractor,
    preparation_worker::{Outcome as PreparationOutcome, PreparationWorker},
    prepare::AudioPreparer,
    process::ProcessRunner,
    rate_limit::RateLimiter,
    request::RequestService,
    resolver::MetadataPolicy,
    router::Router,
    sandbox::Sandbox,
    session::Session,
    source::SourcePolicy,
    supervisor::Backoff,
    worker::{Outcome as ResolutionOutcome, ResolutionWorker},
    ytdlp::YtDlp,
};
use tracing::{error, info, warn};

const SERVER: &str = "127.0.0.1:6667";
const CHANNEL: &str = "#radio-test";
const NICKNAME: &str = "melobot-dev";
const USERNAME: &str = "community-radio-dev";
const CERTIFICATE_BUNDLE: &str = "/etc/ssl/cert.pem";

const QUEUE_CAPACITY: u32 = 100;
const IDLE_INTERVAL: Duration = Duration::from_secs(1);

const ANNOUNCEMENT_INTERVAL: Duration = Duration::from_secs(3600);

const ANNOUNCEMENT_CHANNEL: &str = "#random";

const ANNOUNCEMENT: &str = "DRK Radio | Community-operated radio. \
     Use !listen to tune in, !now for the current track, \
     or join #drk-radio to request music.";

const INTERACTION_CHANNELS: &[&str] = &[
    "#random",
    "#media",
    "#hackers",
    "#memes",
    "#philosophy",
    "#markets",
    "#math",
    "#lunardao",
    "#fit",
    "#cypherpunks",
    "#pol",
    "#ftp",
];

fn source_policy() -> SourcePolicy {
    SourcePolicy::new(vec!["www.youtube.com".into(), "youtube.com".into(), "youtu.be".into()])
}

fn main() {
    tracing_subscriber::fmt().with_target(false).init();

    if let Err(err) = smol::block_on(run()) {
        error!("{err}");
        std::process::exit(1);
    }
}

async fn run() -> Result<(), Box<dyn std::error::Error>> {
    let channel = std::env::var("RADIO_CHANNEL").unwrap_or_else(|_| CHANNEL.to_owned());

    let nickname = std::env::var("RADIO_NICKNAME").unwrap_or_else(|_| NICKNAME.to_owned());

    if !channel.starts_with('#') ||
        channel.len() < 2 ||
        channel.len() > 64 ||
        channel.contains(',') ||
        channel.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return Err("Invalid radio channel".into())
    }

    if nickname.is_empty() ||
        nickname.len() > 32 ||
        !nickname
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
    {
        return Err("Invalid radio nickname".into())
    }

    let mut args = std::env::args_os().skip(1);

    let directory = PathBuf::from(args.next().ok_or("A test directory is required")?);

    if args.next().is_some() {
        return Err("Unexpected arguments".into())
    }

    let directory = directory.canonicalize()?;
    let database_path = directory.join("radio.sqlite3");
    let cache_path = directory.join("cache");

    let certificate_bundle = Path::new(CERTIFICATE_BUNDLE);

    {
        let mut database = Database::open(&database_path)?;
        let cache = AudioCache::open(&cache_path, DEFAULT_CACHE_CAPACITY)?;

        database.recover_interrupted_playback()?;

        community_radio::library::Library::reconcile(&database, &cache)?;
    }

    let requests =
        RequestService::new(Database::open(&database_path)?, source_policy(), QUEUE_CAPACITY);

    let resolver = Extractor::new(
        YtDlp::default(),
        Sandbox::online(ProcessRunner::default(), certificate_bundle),
    );

    let resolution = ResolutionWorker::new(
        Database::open(&database_path)?,
        Box::new(resolver),
        source_policy(),
        MetadataPolicy::default(),
    );

    let preparation = PreparationWorker::new(
        Database::open(&database_path)?,
        AudioCache::open(&cache_path, DEFAULT_CACHE_CAPACITY)?,
        AudioPreparer::new(certificate_bundle),
        source_policy(),
    );

    let worker = thread::Builder::new().name("radio-preparation".into()).spawn(move || {
        if let Err(err) = process_requests(resolution, preparation) {
            error!("Media worker stopped: {err}");
        }
    })?;

    let broadcast_database = database_path.clone();
    let broadcast_cache = cache_path.clone();

    let standby = PathBuf::from("data/standby/silence-1s.ogg").canonicalize()?;

    let radio = thread::Builder::new().name("radio-http".into()).spawn(move || {
        if let Err(err) = broadcast::run(broadcast_database, broadcast_cache, standby) {
            error!("Radio server stopped: {err}");
            std::process::exit(1);
        }
    })?;

    let configured_channels = std::env::var("RADIO_INTERACTION_CHANNELS")
        .unwrap_or_else(|_| INTERACTION_CHANNELS.join(","));

    let mut interaction_channels = Vec::new();

    for room in configured_channels.split(',').map(str::trim) {
        if room.is_empty() ||
            room.eq_ignore_ascii_case(&channel) ||
            room.eq_ignore_ascii_case("#dev")
        {
            continue
        }

        if !room.starts_with('#') ||
            room.len() < 2 ||
            room.len() > 24 ||
            room.chars().any(|c| c.is_whitespace() || c.is_control())
        {
            return Err("Invalid interaction channel".into())
        }

        if !interaction_channels.iter().any(|joined: &String| joined.eq_ignore_ascii_case(room)) {
            interaction_channels.push(room.to_owned());
        }
    }

    let mut controller =
        Controller::new(Router::new(channel.clone(), interaction_channels.clone()), requests);

    if let Ok(address) = std::env::var("RADIO_LISTEN_URL") {
        controller = controller.with_listen_url(&address)?;
    }

    let mut command_limit = RateLimiter::new(1, std::time::Duration::from_secs(2));

    let mut request_limit = RateLimiter::new(10, std::time::Duration::from_secs(300));

    let mut global_limit = RateLimiter::new(30, std::time::Duration::from_secs(60));

    let mut backoff = Backoff::default();

    let mut next_announcement = std::time::Instant::now() + ANNOUNCEMENT_INTERVAL;

    info!(directory = %directory.display(), "Radio integration test started");

    loop {
        if worker.is_finished() || radio.is_finished() {
            return Err("Media worker stopped unexpectedly".into())
        }

        info!("Connecting to DarkIRC");

        match Session::connect(SERVER, &nickname, USERNAME, &channel).await {
            Ok(mut session) => {
                let mut join_failed = false;

                for room in &interaction_channels {
                    if let Err(err) = session.join_channel(room).await {
                        warn!(channel = %room, "Channel join failed: {err}");
                        join_failed = true;
                        break
                    }

                    info!(channel = %room, "Additional channel joined");
                }

                if join_failed {
                    smol::Timer::after(backoff.next_delay()).await;
                    continue
                }

                info!(channel = %session.channel(), "IRC session established");

                let connected_at = std::time::Instant::now();

                loop {
                    let received =
                        smol::future::race(async { Some(session.next_message().await) }, async {
                            smol::Timer::after(Duration::from_secs(1)).await;
                            None
                        })
                        .await;

                    if worker.is_finished() || radio.is_finished() {
                        return Err("Media worker stopped unexpectedly".into())
                    }

                    if std::time::Instant::now() >= next_announcement {
                        next_announcement = std::time::Instant::now() + ANNOUNCEMENT_INTERVAL;

                        if interaction_channels.iter().any(|room| room == ANNOUNCEMENT_CHANNEL) {
                            if let Err(err) =
                                session.send_to(ANNOUNCEMENT_CHANNEL, ANNOUNCEMENT).await
                            {
                                warn!("Radio announcement failed: {err}");
                                break
                            }

                            info!("Radio announcement sent");
                        }
                    }

                    let message = match received {
                        Some(Ok(message)) => message,
                        Some(Err(err)) => {
                            warn!("IRC session ended: {err}");
                            break
                        }
                        None => continue,
                    };

                    if worker.is_finished() || radio.is_finished() {
                        return Err("Media worker stopped unexpectedly".into())
                    }

                    match Command::parse(&message.body) {
                        Ok(None) | Err(CommandError::UnknownCommand) => continue,
                        _ => {}
                    }

                    let command = message.body.split_ascii_whitespace().next().unwrap_or_default();

                    if command.starts_with('!') {
                        if !command_limit.allow(&message.nickname) || !global_limit.allow("station")
                        {
                            continue
                        }

                        if command.eq_ignore_ascii_case("!request") &&
                            !request_limit.allow(&message.nickname)
                        {
                            if let Err(err) = session.send_to(
                                &message.channel,
                                "Request limit reached (10 per 5 minutes). Please try again later."
                            ).await {
                                warn!("IRC response failed: {err}");
                                break
                            }

                            continue
                        }
                    }

                    let (returned_controller, response) = smol::unblock(move || {
                        let response = controller.handle(&message);

                        (controller, response)
                    })
                    .await;

                    controller = returned_controller;

                    if let Some(response) = response {
                        let mut failed = false;

                        for line in response.body.lines() {
                            if let Err(err) = session.send_to(&response.channel, line).await {
                                warn!("IRC response failed: {err}");
                                failed = true;
                                break
                            }
                        }

                        if failed {
                            break
                        }
                    }
                }

                if connected_at.elapsed() >= Duration::from_secs(60) {
                    backoff.reset();
                }
            }

            Err(err) => {
                warn!("IRC connection failed: {err}");
            }
        }

        let delay = backoff.next_delay();

        info!(seconds = delay.as_secs(), "Waiting to reconnect");

        smol::Timer::after(delay).await;
    }
}

fn process_requests(
    mut resolution: ResolutionWorker,
    preparation: PreparationWorker,
) -> Result<(), Box<dyn std::error::Error>> {
    loop {
        let resolved = match resolution.process_next()? {
            ResolutionOutcome::Idle => false,

            ResolutionOutcome::Resolved(id) => {
                info!(request_id = id, "Source resolved");
                true
            }

            ResolutionOutcome::Failed(id) => {
                warn!(request_id = id, "Source resolution failed");
                true
            }
        };

        let prepared = match preparation.process_next()? {
            PreparationOutcome::Idle => false,
            PreparationOutcome::Ready(_) => true,
            PreparationOutcome::Failed(_) => true,
        };

        if !resolved && !prepared {
            thread::sleep(IDLE_INTERVAL);
        }
    }
}
