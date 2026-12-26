use std::{
    fs::{File, TryLockError},
    io,
    path::Path,
    thread,
    time::Duration,
};

use community_radio::{
    broadcast,
    cache::AudioCache,
    catalog::SharedCatalog,
    commands::{Command, CommandError},
    controller::Controller,
    database::Database,
    extractor::Extractor,
    preparation_worker::{Outcome as PreparationOutcome, PreparationWorker},
    prepare::AudioPreparer,
    process::ProcessRunner,
    rate_limit::RateLimiter,
    redirect::RedirectResolver,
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

use crate::config::Config;

const IDLE_INTERVAL: Duration = Duration::from_secs(1);

fn lock_station(database_path: &Path) -> io::Result<File> {
    let resolved;

    let database_path = if database_path.is_symlink() {
        resolved = database_path.canonicalize()?;
        resolved.as_path()
    } else {
        database_path
    };

    let directory = database_path
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."));

    let lock = File::open(directory)?;

    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(io::Error::new(
            io::ErrorKind::WouldBlock,
            "Another Community Radio instance is using this database directory",
        )),
        Err(TryLockError::Error(err)) => Err(err),
    }
}

pub async fn run(config: Config) -> Result<(), Box<dyn std::error::Error>> {
    let channel = config.irc.channel.clone();
    let nickname = config.irc.nickname.clone();
    let interaction_channels = config.irc.interaction_channels.clone();

    let database_path = config.storage.database.clone();
    let cache_path = config.storage.cache_dir.clone();
    let cache_capacity = config.storage.cache_capacity_gib * 1024 * 1024 * 1024;

    if let Some(parent) = database_path.parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent)?;
        }
    }

    // Keep exclusive ownership throughout recovery and broadcasting.
    let _station_lock = lock_station(&database_path)?;

    let recovery_cache = AudioCache::open(&cache_path, cache_capacity)?;
    let _cache_lock = File::open(&cache_path)?;

    match _cache_lock.try_lock() {
        Ok(()) => {}
        Err(TryLockError::WouldBlock) => {
            return Err("Community Radio cache directory is already locked".into())
        }
        Err(TryLockError::Error(err)) => return Err(err.into()),
    }

    let certificate_bundle = &config.media.certificate_bundle;

    let source_policy = || SourcePolicy::new(config.media.allowed_hosts.clone());

    {
        let mut database = Database::open(&database_path)?;

        let recovered = database.recover_interrupted_resolutions()?;

        if recovered > 0 {
            info!(requests = recovered, "Recovered interrupted media resolutions");
        }

        database.recover_interrupted_playback()?;

        community_radio::library::Library::reconcile(&database, &recovery_cache)?;
    }

    let requests = RequestService::new(
        Database::open(&database_path)?,
        source_policy(),
        config.requests.queue_capacity,
    )
    .with_max_outstanding(config.requests.max_outstanding_per_user);

    let catalog = SharedCatalog::default();

    let mut controller =
        Controller::new(Router::new(channel.clone(), interaction_channels.clone()), requests)
            .with_catalog(catalog.clone());

    if let Some(address) = &config.broadcast.listen_url {
        controller = controller.with_listen_url(address)?;
    }

    #[cfg(feature = "p2p")]
    if let Some(address) = config.native.as_ref().and_then(|native| native.listen_url.as_ref()) {
        controller = controller.with_native_listen_url(address)?;
    }

    let resolver = Extractor::new(
        YtDlp::default(),
        Sandbox::online(ProcessRunner::default(), certificate_bundle),
    );

    let resolution = ResolutionWorker::new(
        Database::open(&database_path)?,
        Box::new(resolver),
        source_policy(),
        MetadataPolicy::default(),
    )
    .with_redirect_resolver(RedirectResolver::new(certificate_bundle));

    let preparation = PreparationWorker::new(
        Database::open(&database_path)?,
        AudioCache::open(&cache_path, cache_capacity)?,
        AudioPreparer::new(certificate_bundle),
        source_policy(),
    )
    .with_prefetch_limit(config.requests.prefetch_limit);

    let worker = thread::Builder::new().name("radio-preparation".into()).spawn(move || {
        if let Err(err) = process_requests(resolution, preparation) {
            error!("Media worker stopped: {err}");
        }
    })?;

    let broadcast_database = database_path.clone();
    let broadcast_cache = cache_path.clone();
    let bind = config.broadcast.bind;

    let limits = broadcast::BroadcastLimits {
        max_listeners: config.broadcast.max_listeners,
        max_connections: config.broadcast.max_connections,
        cache_capacity,
        library_limit: config.storage.library_limit,
    };

    #[cfg(feature = "p2p")]
    let native = config.native.as_ref().map(|native| community_radio::p2p::service::NativeConfig {
        bind: native.bind,
        max_listeners: native.max_listeners,
        max_connections: native.max_connections,
    });

    let ident_config = config.idents.clone();
    let station_name = config.broadcast.station_name.clone();

    let radio = thread::Builder::new().name("radio-http".into()).spawn(move || {
        if let Err(err) = broadcast::run_station(
            broadcast::StationPaths { database: broadcast_database, cache: broadcast_cache },
            bind,
            limits,
            catalog,
            ident_config,
            station_name,
            #[cfg(feature = "p2p")]
            native,
        ) {
            error!("Radio server stopped: {err}");
            std::process::exit(1);
        }
    })?;

    let mut command_limit = RateLimiter::new(1, std::time::Duration::from_secs(2));

    let mut request_limit = RateLimiter::new(10, std::time::Duration::from_secs(300));

    let mut global_limit = RateLimiter::new(30, std::time::Duration::from_secs(60));

    let mut backoff = Backoff::default();

    let announcement_interval = Duration::from_secs(config.announcements.interval_seconds);

    let mut next_announcement = std::time::Instant::now() + announcement_interval;

    info!(
        nickname = %nickname,
        channel = %channel,
        database = %database_path.display(),
        "Community radio runtime started"
    );

    loop {
        if worker.is_finished() || radio.is_finished() {
            return Err("Media worker stopped unexpectedly".into())
        }

        info!("Connecting to DarkIRC");

        match Session::connect(&config.irc.server, &nickname, &config.irc.username, &channel).await
        {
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
                    let received = session.poll_message(Duration::from_secs(1)).await;

                    if worker.is_finished() || radio.is_finished() {
                        return Err("Media worker stopped unexpectedly".into())
                    }

                    if config.announcements.enabled &&
                        std::time::Instant::now() >= next_announcement
                    {
                        let (returned_controller, now_playing) = smol::unblock(move || {
                            let now_playing = controller.now();

                            (controller, now_playing)
                        })
                        .await;

                        controller = returned_controller;

                        let announcement =
                            config.announcements.message.replace("{now_playing}", &now_playing);

                        let mut failed = false;

                        for line in announcement.lines() {
                            if line.trim().is_empty() {
                                continue
                            }

                            if let Err(err) =
                                session.send_to(&config.announcements.channel, line).await
                            {
                                warn!("Radio announcement failed: {err}");
                                failed = true;
                                break
                            }
                        }

                        if failed {
                            break
                        }

                        next_announcement = std::time::Instant::now() + announcement_interval;

                        info!(
                            channel = %config.announcements.channel,
                            "Radio announcement sent"
                        );
                    }

                    let message = match received {
                        Ok(Some(message)) => message,
                        Err(err) => {
                            warn!("IRC session ended: {err}");
                            break
                        }
                        Ok(None) => continue,
                    };

                    if worker.is_finished() || radio.is_finished() {
                        return Err("Media worker stopped unexpectedly".into())
                    }

                    match Command::parse(&message.body) {
                        Ok(None) | Err(CommandError::UnknownCommand) => continue,
                        _ if message.channel == channel => {}
                        Ok(Some(
                            Command::Now |
                            Command::Listen |
                            Command::ListenBrowser |
                            Command::ListenMpv |
                            Command::ListenFfplay |
                            Command::ListenVlc |
                            Command::ListenNative |
                            Command::ListenHelp,
                        )) if message.channel == "#random" => {}
                        _ => continue,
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
