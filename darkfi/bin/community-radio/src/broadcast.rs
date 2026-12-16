use std::{
    io::{self, BufReader, Read},
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

use crate::{
    admin::{self, Removal},
    audio::{CHANNELS, SAMPLE_RATE},
    cache::{AudioCache, DEFAULT_CACHE_CAPACITY},
    catalog::{CatalogTrack, SharedCatalog},
    database::{Database, PlaybackOutcome},
    http::HttpServer,
    hub::SharedHub,
    idents::{IdentConfig, IdentScheduler},
    library::Library,
    ogg::PageReader,
    pcm::StreamEncoder,
    playback::{default_mixer, BufferedTrack, BLOCK_SAMPLES, MAX_BOUNDARY_SILENCE_SAMPLES},
};
use tracing::{info, warn};

#[cfg(feature = "p2p")]
use crate::p2p::{
    message::RadioMetadata,
    metadata::{
        MetadataText, DEFAULT_STATION_NAME, MODE_AUTODJ, MODE_COMMUNITY, MODE_IDENT, MODE_STANDBY,
    },
};

const ADDRESS: &str = "127.0.0.1:8000";

const STATISTICS_INTERVAL: Duration = Duration::from_secs(60);

#[derive(Clone)]
struct NowPlaying {
    request_id: i64,
    title: String,
    artist: Option<String>,
    duration: u64,
    started: Instant,
    automatic: bool,
}

#[derive(Default)]
pub(crate) struct Broadcast {
    pub(crate) hub: SharedHub,
    now_playing: Option<NowPlaying>,
    ident_playing: bool,
    #[cfg(feature = "p2p")]
    station_name: String,
    upcoming: Vec<serde_json::Value>,
    community_queue: Vec<serde_json::Value>,
    queue_mode: String,
    pub(crate) catalog: SharedCatalog,
    catalog_refreshed: Option<Instant>,
}

impl Broadcast {
    #[cfg(feature = "p2p")]
    pub fn set_station_name(&mut self, name: &str) {
        let name = MetadataText::sanitized(name);

        self.station_name = if name.as_str().is_empty() {
            DEFAULT_STATION_NAME.to_owned()
        } else {
            name.as_str().to_owned()
        };
    }

    #[cfg(feature = "p2p")]
    fn native_metadata(&self, position: u64) -> RadioMetadata {
        let station = if self.station_name.trim().is_empty() {
            DEFAULT_STATION_NAME
        } else {
            &self.station_name
        };

        let mut metadata = RadioMetadata {
            stream_id: 0,
            position,
            duration: 0,
            elapsed: 0,
            mode: MODE_STANDBY,
            station: MetadataText::sanitized(station),
            title: MetadataText::default(),
            artist: MetadataText::default(),
        };

        if self.ident_playing {
            metadata.mode = MODE_IDENT;
            metadata.title = MetadataText::sanitized("Station identification");
        } else if let Some(track) = &self.now_playing {
            metadata.mode = if track.automatic { MODE_AUTODJ } else { MODE_COMMUNITY };

            metadata.title = MetadataText::sanitized(&track.title);

            metadata.artist = MetadataText::sanitized(track.artist.as_deref().unwrap_or_default());

            metadata.duration = track.duration;
            metadata.elapsed = track.started.elapsed().as_secs().min(track.duration);
        }

        metadata
    }

    pub(crate) fn status_json(&self) -> serde_json::Value {
        if self.ident_playing {
            return serde_json::json!({
                "on_air": true,
                "listeners": self.hub.lock().unwrap().statistics().subscribers,
                "state": "playing",
                "mode": "ident",
                "track_id": null,
                "title": "Station identification",
                "artist": null,
                "duration": 0,
                "elapsed": 0,
                "upcoming": self.upcoming,
                "community_queue": self.community_queue,
                "autodj_queue": self.catalog.lock().unwrap().upcoming,
                "queue_mode": self.queue_mode,
            })
        }
        match &self.now_playing {
            Some(track) => serde_json::json!({
                "on_air": true,
                "listeners": self.hub.lock().unwrap().statistics().subscribers,
                "state": "playing",
                "mode": if track.automatic { "autodj" } else { "community" },
                "track_id": track.request_id,
                "title": track.title,
                "artist": track.artist,
                "duration": track.duration,
                "elapsed": track.started.elapsed()
                    .as_secs()
                    .min(track.duration),
                "upcoming": self.upcoming,
                "community_queue": self.community_queue,
                "autodj_queue": self.catalog.lock().unwrap().upcoming,
                "queue_mode": self.queue_mode,
            }),

            None => serde_json::json!({
                "on_air": false,
                "listeners": self.hub.lock().unwrap().statistics().subscribers,
                "state": "standby",
                "mode": "standby",
                "track_id": null,
                "title": null,
                "artist": null,
                "duration": 0,
                "elapsed": 0,
                "upcoming": self.upcoming,
                "community_queue": self.community_queue,
                "autodj_queue": self.catalog.lock().unwrap().upcoming,
                "queue_mode": self.queue_mode,
            }),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct BroadcastLimits {
    pub max_listeners: usize,
    pub max_connections: usize,
    pub cache_capacity: u64,
    pub library_limit: usize,
}

impl Default for BroadcastLimits {
    fn default() -> Self {
        Self {
            max_listeners: 100,
            max_connections: 128,
            cache_capacity: DEFAULT_CACHE_CAPACITY,
            library_limit: crate::library::LIBRARY_LIMIT,
        }
    }
}

pub fn run(
    database_path: PathBuf,
    cache_path: PathBuf,
    _silence: PathBuf,
) -> Result<(), Box<dyn std::error::Error>> {
    run_at(database_path, cache_path, ADDRESS.parse()?)
}

pub fn run_at(
    database_path: PathBuf,
    cache_path: PathBuf,
    address: SocketAddr,
) -> Result<(), Box<dyn std::error::Error>> {
    run_with_limits(database_path, cache_path, address, BroadcastLimits::default())
}

pub fn run_with_limits(
    database_path: PathBuf,
    cache_path: PathBuf,
    address: SocketAddr,
    limits: BroadcastLimits,
) -> Result<(), Box<dyn std::error::Error>> {
    run_with_catalog(database_path, cache_path, address, limits, SharedCatalog::default())
}

pub fn run_with_catalog(
    database_path: PathBuf,
    cache_path: PathBuf,
    address: SocketAddr,
    limits: BroadcastLimits,
    catalog: SharedCatalog,
) -> Result<(), Box<dyn std::error::Error>> {
    run_with_transports(
        database_path,
        cache_path,
        address,
        limits,
        catalog,
        #[cfg(feature = "p2p")]
        None,
    )
}

pub fn run_with_transports(
    database_path: PathBuf,
    cache_path: PathBuf,
    address: SocketAddr,
    limits: BroadcastLimits,
    catalog: SharedCatalog,
    #[cfg(feature = "p2p")] native: Option<crate::p2p::service::NativeConfig>,
) -> Result<(), Box<dyn std::error::Error>> {
    run_with_idents(
        database_path,
        cache_path,
        address,
        limits,
        catalog,
        None,
        #[cfg(feature = "p2p")]
        native,
    )
}

pub fn run_with_idents(
    database_path: PathBuf,
    cache_path: PathBuf,
    address: SocketAddr,
    limits: BroadcastLimits,
    catalog: SharedCatalog,
    ident_config: Option<IdentConfig>,
    #[cfg(feature = "p2p")] native: Option<crate::p2p::service::NativeConfig>,
) -> Result<(), Box<dyn std::error::Error>> {
    run_station(
        StationPaths { database: database_path, cache: cache_path },
        address,
        limits,
        catalog,
        ident_config,
        None,
        #[cfg(feature = "p2p")]
        native,
    )
}

pub struct StationPaths {
    pub database: PathBuf,
    pub cache: PathBuf,
}

pub fn run_station(
    paths: StationPaths,
    address: SocketAddr,
    limits: BroadcastLimits,
    catalog: SharedCatalog,
    ident_config: Option<IdentConfig>,
    _station_name: Option<String>,
    #[cfg(feature = "p2p")] native: Option<crate::p2p::service::NativeConfig>,
) -> Result<(), Box<dyn std::error::Error>> {
    let StationPaths { database: database_path, cache: cache_path } = paths;
    let database_path = database_path.canonicalize()?;
    let cache_path = cache_path.canonicalize()?;

    let mut database = Database::open(&database_path)?;
    let administration = admin::start(&database_path)?;

    let server = HttpServer::bind(address, limits.max_listeners, limits.max_connections)?;

    let broadcast = Arc::new(Mutex::new(Broadcast { catalog, ..Broadcast::default() }));

    #[cfg(feature = "p2p")]
    if let Some(name) = _station_name.as_deref() {
        broadcast.lock().unwrap().set_station_name(name);
    }

    let idents = ident_config.map(IdentScheduler::load).transpose()?;

    let mut encoder = StreamEncoder::open()?;
    let output = encoder.take_output()?;

    let publisher = broadcast.clone();

    thread::Builder::new().name("radio-publisher".into()).spawn(move || {
        if let Err(err) = publish_audio(output, &publisher) {
            tracing::error!("Audio publisher stopped: {err}");

            std::process::exit(1);
        }
    })?;

    let playback = broadcast.clone();

    thread::Builder::new().name("radio-broadcast".into()).spawn(move || {
        if let Err(err) = playback_loop(
            &mut database,
            &cache_path,
            &playback,
            &mut encoder,
            limits,
            administration,
            idents,
        ) {
            tracing::error!("Playback engine stopped: {err}");

            drop(encoder);

            std::process::exit(1);
        }
    })?;

    let statistics = broadcast.clone();
    let http_statistics = server.statistics();

    thread::Builder::new().name("radio-statistics".into()).spawn(move || loop {
        thread::sleep(STATISTICS_INTERVAL);

        let hub = statistics.lock().unwrap().hub.clone();

        let hub_statistics = hub.lock().unwrap().statistics();

        let listeners = hub_statistics.subscribers;
        let peak_listeners = hub_statistics.peak_subscribers;
        let slow_listener_drops = hub_statistics.slow_subscriber_drops;
        let listener_rejections = hub_statistics.subscriber_rejections;

        info!(
            listeners,
            peak_listeners,
            http_listeners = hub_statistics.http_subscribers,
            native_listeners = hub_statistics.native_subscribers,
            max_http_listeners = limits.max_listeners,
            http_connections = http_statistics.connections(),
            max_http_connections = limits.max_connections,
            slow_listener_drops,
            listener_rejections,
            connection_rejections = http_statistics.rejections(),
            "Broadcast statistics"
        );
    })?;

    #[cfg(feature = "p2p")]
    let _native_service = native.and_then(|config| {
        let hub = broadcast.lock().unwrap().hub.clone();

        match crate::p2p::service::NativeService::start(config, hub) {
            Ok(service) => Some(service),

            Err(err) => {
                warn!("Unable to start native radio service: {err}");

                None
            }
        }
    });

    server.run(broadcast)?;

    Ok(())
}

struct PlaybackClock {
    deadline: Instant,
    position: u64,
}

impl PlaybackClock {
    fn new() -> Self {
        Self { deadline: Instant::now(), position: 0 }
    }

    fn position(&self) -> u64 {
        self.position
    }

    fn write(&mut self, encoder: &mut StreamEncoder, samples: &[f32]) -> io::Result<()> {
        for block in samples.chunks(BLOCK_SAMPLES) {
            let now = Instant::now();

            if self.deadline < now {
                self.deadline = now;
            }

            if let Some(delay) = self.deadline.checked_duration_since(now) {
                thread::sleep(delay);
            }

            encoder.write_block(block)?;

            let frames = block.len() / CHANNELS as usize;

            self.position = self.position.saturating_add(frames as u64);

            self.deadline += Duration::from_secs_f64(frames as f64 / SAMPLE_RATE as f64);
        }

        Ok(())
    }
}

fn publish_queue(
    database: &Database,
    cache_path: &Path,
    broadcast: &Mutex<Broadcast>,
) -> Result<(), Box<dyn std::error::Error>> {
    let requests = database.ranked_queue(10)?;

    let mut community = Vec::new();

    for entry in requests {
        let id = entry.request.id;
        let metadata = database.get_resolved_request(id)?;

        let title =
            metadata.as_ref().map(|track| track.metadata.title()).unwrap_or("Awaiting metadata");

        let artist = metadata.as_ref().and_then(|track| track.metadata.artist());

        let duration = metadata.as_ref().map(|track| track.metadata.duration()).unwrap_or(0);

        community.push(serde_json::json!({
            "id": id,
            "title": title,
            "artist": artist,
            "duration": duration,
            "status": entry.request.status,
            "votes": entry.votes,
        }));
    }

    let candidates = Library::available(database, cache_path)?;

    let mut automatic = Vec::new();

    for id in Library::upcoming(database, &candidates, 10)? {
        if let Some(track) = database.get_resolved_request(id)? {
            automatic.push(CatalogTrack {
                id,
                title: track.metadata.title().to_owned(),
                artist: track.metadata.artist().map(str::to_owned),
                duration: track.metadata.duration(),
                votes: database.recording_vote_count(id)?,
            });
        }
    }

    let refresh_library = {
        let state = broadcast.lock().unwrap();

        state
            .catalog_refreshed
            .map(|time| time.elapsed() >= Duration::from_secs(30))
            .unwrap_or(true)
    };

    let library = if refresh_library {
        let mut tracks = Vec::new();

        for &id in &candidates {
            if let Some(track) = database.get_resolved_request(id)? {
                tracks.push(CatalogTrack {
                    id,
                    title: track.metadata.title().to_owned(),
                    artist: track.metadata.artist().map(str::to_owned),
                    duration: track.metadata.duration(),
                    votes: database.recording_vote_count(id)?,
                });
            }
        }

        tracks.sort_by(|a, b| {
            a.title.to_lowercase().cmp(&b.title.to_lowercase()).then_with(|| a.id.cmp(&b.id))
        });

        Some(tracks)
    } else {
        None
    };

    let mut state = broadcast.lock().unwrap();

    if community.is_empty() {
        state.upcoming = automatic
            .iter()
            .map(|track| {
                serde_json::json!({
                    "id": track.id,
                    "title": track.title,
                    "artist": track.artist,
                    "duration": track.duration,
                    "status": "cached",
                    "votes": track.votes,
                })
            })
            .collect();

        state.queue_mode = "autodj".into();
    } else {
        state.upcoming = community.clone();
        state.queue_mode = "community".into();
    }

    state.community_queue = community;

    if library.is_some() {
        state.catalog_refreshed = Some(Instant::now());
    }

    let mut catalog = state.catalog.lock().unwrap();

    catalog.upcoming = automatic;

    if let Some(library) = library {
        catalog.library = library;
    }

    Ok(())
}

fn publish_metadata(
    database: &Database,
    broadcast: &Mutex<Broadcast>,
    id: i64,
    elapsed: Duration,
    automatic: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let track = database.get_resolved_request(id)?.ok_or("Missing playback metadata")?;

    let started = Instant::now();

    broadcast.lock().unwrap().now_playing = Some(NowPlaying {
        request_id: id,
        title: track.metadata.title().to_owned(),
        artist: track.metadata.artist().map(str::to_owned),
        duration: track.metadata.duration(),
        started: started.checked_sub(elapsed).unwrap_or(started),
        automatic,
    });

    info!(request_id = id, automatic, title = track.metadata.title(), "Playing track");

    Ok(())
}

fn invalidate_cached_track(
    database: &Database,
    cache: &AudioCache,
    id: i64,
) -> Result<(), Box<dyn std::error::Error>> {
    database.invalidate_cached_audio(id, cache)
}

fn process_removal(
    database: &Database,
    cache: &AudioCache,
    cache_path: &Path,
    broadcast: &Mutex<Broadcast>,
    request: Removal,
) {
    let result = (|| -> Result<bool, Box<dyn std::error::Error>> {
        let Some(cache_id) = database.recording_cache_id(request.request_id)? else {
            return Ok(false)
        };

        database.evict_recording(request.request_id, cache_id, cache)
    })();

    let status = match result {
        Ok(true) => {
            info!(request_id = request.request_id, "Recording removed by administrator");

            broadcast.lock().unwrap().catalog_refreshed = None;

            if let Err(err) = publish_queue(database, cache_path, broadcast) {
                warn!("Unable to refresh library after removal: {err}");
            }

            0
        }

        Ok(false) => 1,

        Err(err) => {
            warn!(request_id = request.request_id, "Recording removal failed: {err}");

            4
        }
    };

    let _ = request.response.try_send(status);
}

fn publish_native_metadata(_broadcast: &Mutex<Broadcast>, _position: u64) {
    #[cfg(feature = "p2p")]
    {
        let (hub, metadata) = {
            let state = _broadcast.lock().unwrap();

            (state.hub.clone(), state.native_metadata(_position))
        };

        hub.lock().unwrap().publish_metadata(metadata);
    }
}

fn playback_loop(
    database: &mut Database,
    cache_path: &Path,
    broadcast: &Mutex<Broadcast>,
    encoder: &mut StreamEncoder,
    limits: BroadcastLimits,
    administration: std::sync::mpsc::Receiver<Removal>,
    mut idents: Option<IdentScheduler>,
) -> Result<(), Box<dyn std::error::Error>> {
    database.recover_interrupted_playback()?;

    let cache = AudioCache::open(cache_path, limits.cache_capacity)?;

    Library::prune_with_limit(database, &cache, cache_path, limits.library_limit)?;

    let mixer = default_mixer()?;
    let reserve = mixer.samples();
    let lookahead = reserve + MAX_BOUNDARY_SILENCE_SAMPLES;

    let mut clock = PlaybackClock::new();

    let silence = vec![0.0f32; BLOCK_SAMPLES];

    let mut current: Option<(i64, BufferedTrack)> = None;

    let mut standby_active = false;

    let mut queue_updated_at = Instant::now();

    loop {
        if let Ok(request) = administration.try_recv() {
            process_removal(database, &cache, cache_path, broadcast, request);
        }
        if queue_updated_at.elapsed() >= Duration::from_secs(3) {
            if let Err(err) = publish_queue(database, cache_path, broadcast) {
                warn!("Unable to refresh upcoming tracks: {err}");
            }

            queue_updated_at = Instant::now();
        }
        if current.is_none() {
            let selected = match database.claim_ready_request()? {
                Some(request) => Some((request.id, false)),

                None => {
                    let candidates = Library::available(database, cache_path)?;

                    match Library::select_persistent(database, &candidates)? {
                        Some(id) if database.claim_library_track(id)? => Some((id, true)),

                        _ => None,
                    }
                }
            };

            let Some((id, automatic)) = selected else {
                if !standby_active {
                    info!("Radio entering standby");
                    standby_active = true;
                }

                broadcast.lock().unwrap().now_playing = None;

                publish_native_metadata(broadcast, clock.position());

                clock.write(encoder, &silence)?;

                continue
            };

            if automatic {
                info!(request_id = id, "Auto DJ selected track");
            }
            let cache_id = database.recording_cache_id(id)?.unwrap_or(id);
            let path = cache.track_path(cache_id)?;

            match BufferedTrack::open(&path) {
                Ok(track) => {
                    if standby_active {
                        info!("Radio leaving standby");
                        standby_active = false;
                    }

                    publish_metadata(database, broadcast, id, Duration::ZERO, automatic)?;

                    publish_native_metadata(broadcast, clock.position());

                    current = Some((id, track));
                }

                Err(err) => {
                    warn!(request_id = id, "Unable to open audio: {err}");

                    database.finish_playback(id, PlaybackOutcome::Failed)?;

                    invalidate_cached_track(database, &cache, id)?;

                    continue
                }
            }
        }

        let (id, mut track) = current.take().unwrap();

        if database.skip_requested(id)? {
            if !database.finish_playback(id, PlaybackOutcome::Skipped)? {
                return Err("Unable to finalize skip".into())
            }

            database.record_playback(id)?;

            Library::prune_with_limit(database, &cache, cache_path, limits.library_limit)?;

            broadcast.lock().unwrap().now_playing = None;

            info!(request_id = id, "Track skipped");

            continue
        }

        let block = match track.next_block(lookahead) {
            Ok(block) => block,

            Err(err) => {
                warn!(request_id = id, "Audio decoding failed: {err}");

                database.finish_playback(id, PlaybackOutcome::Failed)?;

                invalidate_cached_track(database, &cache, id)?;

                broadcast.lock().unwrap().now_playing = None;

                continue
            }
        };

        if !block.is_empty() {
            clock.write(encoder, &block)?;

            current = Some((id, track));

            continue
        }

        if track.ended() {
            let trimmed = track.trim_trailing_silence();

            if trimmed > 0 {
                info!(request_id = id, samples = trimmed, "Trailing silence removed");
            }

            while track.remaining() > reserve {
                if database.skip_requested(id)? {
                    break
                }

                let samples = (track.remaining() - reserve).min(BLOCK_SAMPLES);

                let block = track.take(samples);

                clock.write(encoder, &block)?;
            }
        }

        let ident_due = idents.as_ref().is_some_and(IdentScheduler::is_due);

        if track.ended() &&
            track.remaining() == reserve &&
            !database.skip_requested(id)? &&
            !ident_due
        {
            database.record_playback(id)?;

            let successor = match database.next_ready_request()? {
                Some(request) => Some((request.id, false)),

                None => {
                    let candidates = Library::available(database, cache_path)?;

                    Library::select_persistent(database, &candidates)?.map(|id| (id, true))
                }
            };

            if let Some((next_id, automatic)) = successor {
                let cache_id = database.recording_cache_id(next_id)?.unwrap_or(next_id);

                let path = cache.track_path(cache_id)?;

                match BufferedTrack::open(&path) {
                    Ok(mut next) => {
                        // Prepare the incoming audio before
                        // committing the database handover.
                        next.fill(lookahead)?;

                        let trimmed = next.trim_leading_silence();

                        if trimmed > 0 {
                            info!(
                                request_id = next_id,
                                samples = trimmed,
                                "Leading silence removed"
                            );
                        }

                        let offset = Duration::from_secs_f64(
                            trimmed as f64 / (SAMPLE_RATE as f64 * CHANNELS as f64),
                        );

                        if next.remaining() >= reserve && !database.skip_requested(id)? {
                            let outgoing = track.take(reserve);
                            let incoming = next.take(reserve);

                            let mixed = mixer.mix(&outgoing, &incoming)?;

                            if database.handover_playback(id, next_id)? {
                                info!(from = id, to = next_id, "Crossfade started");

                                publish_metadata(database, broadcast, next_id, offset, automatic)?;

                                publish_native_metadata(broadcast, clock.position());

                                clock.write(encoder, &mixed)?;

                                Library::prune_with_limit(
                                    database,
                                    &cache,
                                    cache_path,
                                    limits.library_limit,
                                )?;
                                current = Some((next_id, next));

                                continue
                            }

                            // Handover rejected, for example
                            // because a skip vote arrived.
                            // Preserve the outgoing audio
                            // unless the track was skipped.
                            if !database.skip_requested(id)? {
                                clock.write(encoder, &outgoing)?;
                            }
                        }
                    }

                    Err(err) => {
                        warn!(request_id = next_id, "Unable to prepare crossfade: {err}");
                    }
                }
            }
        }

        while track.remaining() > 0 {
            if database.skip_requested(id)? {
                break
            }

            let block = track.take(BLOCK_SAMPLES);

            clock.write(encoder, &block)?;
        }

        let outcome = if database.skip_requested(id)? {
            PlaybackOutcome::Skipped
        } else {
            PlaybackOutcome::Played
        };

        if !database.finish_playback(id, outcome)? {
            return Err("Unable to finalize playback".into())
        }

        match outcome {
            PlaybackOutcome::Played | PlaybackOutcome::Skipped => {
                database.record_playback(id)?;

                Library::prune_with_limit(database, &cache, cache_path, limits.library_limit)?;
            }

            PlaybackOutcome::Failed => {
                invalidate_cached_track(database, &cache, id)?;
            }
        }

        broadcast.lock().unwrap().now_playing = None;

        info!(request_id = id, ?outcome, "Playback finalized");

        if matches!(outcome, PlaybackOutcome::Played) {
            if let Some(scheduler) = idents.as_mut() {
                if let Some(samples) = scheduler.select() {
                    info!("Playing station ident");

                    broadcast.lock().unwrap().ident_playing = true;

                    publish_native_metadata(broadcast, clock.position());

                    let result = clock.write(encoder, samples);

                    broadcast.lock().unwrap().ident_playing = false;

                    result?;

                    scheduler.completed();

                    info!("Station ident completed");
                }
            }
        }
    }
}

fn notify_watchdog() -> io::Result<()> {
    use std::os::unix::net::UnixDatagram;

    let Some(address) = std::env::var_os("NOTIFY_SOCKET") else { return Ok(()) };

    let socket = UnixDatagram::unbound()?;

    if address.as_encoded_bytes().first() == Some(&b'@') {
        use std::os::{linux::net::SocketAddrExt, unix::net::SocketAddr};

        let address = SocketAddr::from_abstract_name(&address.as_encoded_bytes()[1..])?;

        socket.send_to_addr(b"WATCHDOG=1", &address)?;
    } else {
        socket.send_to(b"WATCHDOG=1", Path::new(&address))?;
    }

    Ok(())
}

fn publish_audio(
    input: impl Read,
    broadcast: &Mutex<Broadcast>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut reader = PageReader::new(BufReader::new(input));

    let mut headers = Vec::new();
    let mut header_packets = 0usize;

    while header_packets < 3 {
        let page = reader.next_page()?.ok_or("Missing Vorbis headers")?;

        if headers.is_empty() && !page.beginning() {
            return Err("Missing beginning of stream".into())
        }

        header_packets += page.segments().iter().filter(|&&segment| segment < 255).count();

        if header_packets > 3 || headers.len() >= 16 {
            return Err("Unsupported Vorbis header layout".into())
        }

        if header_packets == 3 && page.segments().last() == Some(&255) {
            return Err("Unsupported Vorbis packet boundary".into())
        }

        headers.push(Arc::new(page));
    }

    let source_serial = headers[0].serial();

    let hub = broadcast.lock().unwrap().hub.clone();

    hub.lock().unwrap().start(headers);

    let mut previous_position = 0u64;

    let mut watchdog_at = Instant::now();

    notify_watchdog()?;

    while let Some(page) = reader.next_page()? {
        if page.serial() != source_serial {
            return Err("Unexpected logical stream".into())
        }

        let previous_granule = previous_position;

        if let Some(position) = page.granule_position() {
            if position < previous_position {
                return Err("Invalid Ogg granule position".into())
            }

            previous_position = position;
        }

        let ended = page.end();

        {
            let mut hub = hub.lock().unwrap();

            hub.publish_audio(Arc::new(page), previous_granule);

            if ended {
                hub.finish();
            }
        }

        if watchdog_at.elapsed() >= Duration::from_secs(5) {
            notify_watchdog()?;
            watchdog_at = Instant::now();
        }

        if ended {
            return Ok(())
        }
    }

    Err("Continuous audio encoder disconnected".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exposes_anonymous_listener_count() {
        let broadcast = Broadcast::default();

        let _receiver = broadcast.hub.lock().unwrap().subscribe(10).unwrap();

        let status = broadcast.status_json();

        assert_eq!(status["listeners"].as_u64(), Some(1));

        assert!(status.get("peak_listeners").is_none());
        assert!(status.get("slow_listener_drops").is_none());
        assert!(status.get("listener_rejections").is_none());
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn shares_hub_between_http_and_native_station() {
        use crate::p2p::station::RadioStation;

        let broadcast = Broadcast::default();

        let station = RadioStation::new(broadcast.hub.clone(), 1);

        let _http = broadcast.hub.lock().unwrap().subscribe(1).unwrap();
        let _native = station.subscribe().unwrap();

        assert_eq!(station.subscriber_count(), 1);
        assert_eq!(broadcast.status_json()["listeners"].as_u64(), Some(2));

        assert!(station.subscribe().is_err());
        assert!(broadcast.hub.lock().unwrap().subscribe(1).is_err());
    }

    #[test]
    fn reports_station_ident_without_request_id() {
        let broadcast = Broadcast { ident_playing: true, ..Broadcast::default() };

        let status = broadcast.status_json();

        assert_eq!(status["on_air"].as_bool(), Some(true));
        assert_eq!(status["mode"].as_str(), Some("ident"));
        assert!(status["track_id"].is_null());
    }
}
