use std::{
    io::{self, Cursor, Read, Seek, SeekFrom},
    sync::{
        atomic::{AtomicU64, Ordering},
        Arc,
    },
    thread,
    time::{Duration, Instant},
};

use community_radio::p2p::{
    client::RadioClient, message::RadioMetadata, onion::normalize_endpoint, register_protocol,
    tor_settings,
};

use darkfi::net::{ChannelPtr, P2p, P2pPtr};
use rodio::{ChannelCount, Decoder, Sample, SampleRate, Source};
use smol::{channel, future, Executor, Timer};
use tracing::{info, warn};
use url::Url;

#[cfg(target_os = "android")]
mod android;

mod metadata;
pub mod stations;
mod visualizer;

pub use visualizer::VisualizerFrame;

use visualizer::{AudioAnalyzer, AudioMeter};

use metadata::MetadataTimeline;

type SharedMetadata = Arc<parking_lot::Mutex<MetadataTimeline>>;

type RadioResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const PAGE_BUFFER: usize = 32;
const PCM_BUFFER: usize = 64;
const PCM_BLOCK: usize = 2048;
const RETRY_DELAY: Duration = Duration::from_secs(2);
const DRAIN_LIMIT: Duration = Duration::from_millis(1500);

pub const DEFAULT_ENDPOINT: &str =
    "tor://tcja623ufujzadop62aophazwiijqu75qs7okamzp4jcvf47f4a6diqd.onion:19080";

struct StreamReader {
    receiver: channel::Receiver<Vec<u8>>,
    current: Cursor<Vec<u8>>,
    position: u64,
}

impl StreamReader {
    fn new(receiver: channel::Receiver<Vec<u8>>) -> Self {
        Self { receiver, current: Cursor::new(Vec::new()), position: 0 }
    }
}

impl Read for StreamReader {
    fn read(&mut self, output: &mut [u8]) -> io::Result<usize> {
        if output.is_empty() {
            return Ok(0)
        }

        loop {
            let count = self.current.read(output)?;

            if count != 0 {
                self.position += count as u64;

                return Ok(count)
            }

            match self.receiver.recv_blocking() {
                Ok(bytes) => self.current = Cursor::new(bytes),

                Err(_) => return Ok(0),
            }
        }
    }
}

impl Seek for StreamReader {
    fn seek(&mut self, position: SeekFrom) -> io::Result<u64> {
        match position {
            SeekFrom::Current(0) => Ok(self.position),

            SeekFrom::Start(position) if position == self.position => Ok(self.position),

            _ => Err(io::Error::new(io::ErrorKind::Unsupported, "Live radio stream cannot seek")),
        }
    }
}

struct RadioSource {
    receiver: channel::Receiver<Vec<Sample>>,
    current: std::vec::IntoIter<Sample>,
    channels: ChannelCount,
    sample_rate: SampleRate,
    silence_remaining: usize,
    meter: Arc<AudioMeter>,
    analyzer: AudioAnalyzer,
    meter_silent: bool,
    consumed_samples: Arc<AtomicU64>,
}

impl Iterator for RadioSource {
    type Item = Sample;

    fn next(&mut self) -> Option<Self::Item> {
        if self.silence_remaining != 0 {
            self.silence_remaining -= 1;

            return Some(0.)
        }

        loop {
            if let Some(sample) = self.current.next() {
                self.consumed_samples.fetch_add(1, Ordering::Relaxed);

                return Some(sample)
            }

            match self.receiver.try_recv() {
                Ok(samples) => {
                    let frame = self.analyzer.analyze(&samples, usize::from(self.channels.get()));

                    self.meter.publish(frame);
                    self.meter_silent = false;
                    self.current = samples.into_iter();
                }

                Err(channel::TryRecvError::Empty) => {
                    if !self.meter_silent {
                        self.analyzer.reset();
                        self.meter.clear();
                        self.meter_silent = true;
                    }

                    self.silence_remaining = usize::from(self.channels.get()) - 1;

                    return Some(0.)
                }

                Err(channel::TryRecvError::Closed) => {
                    self.meter.clear();

                    return None
                }
            }
        }
    }
}

impl Drop for RadioSource {
    fn drop(&mut self) {
        self.meter.clear();
    }
}

impl Source for RadioSource {
    fn current_span_len(&self) -> Option<usize> {
        None
    }

    fn channels(&self) -> ChannelCount {
        self.channels
    }

    fn sample_rate(&self) -> SampleRate {
        self.sample_rate
    }

    fn total_duration(&self) -> Option<Duration> {
        None
    }
}

fn decode_audio(
    pages: channel::Receiver<Vec<u8>>,
    samples: channel::Sender<Vec<Sample>>,
    format: channel::Sender<(ChannelCount, SampleRate)>,
) -> RadioResult<()> {
    let reader = StreamReader::new(pages);

    let mut decoder = Decoder::builder()
        .with_data(reader)
        .with_hint("ogg")
        .with_seekable(false)
        .with_gapless(false)
        .build()?;

    let channels = decoder.channels();
    let sample_rate = decoder.sample_rate();

    format.send_blocking((channels, sample_rate))?;

    let block_size = PCM_BLOCK - PCM_BLOCK % usize::from(channels.get());

    loop {
        let block: Vec<Sample> = decoder.by_ref().take(block_size).collect();

        if block.is_empty() {
            return Ok(())
        }

        if samples.send_blocking(block).is_err() {
            return Ok(())
        }
    }
}

async fn wait_for_channel(p2p: &P2pPtr) -> ChannelPtr {
    loop {
        if let Some(channel) =
            p2p.hosts().channels().into_iter().find(|channel| !channel.is_stopped())
        {
            return channel
        }

        Timer::after(Duration::from_millis(100)).await;
    }
}

async fn receive_audio(
    channel: ChannelPtr,
    sender: channel::Sender<Vec<u8>>,
    metadata: SharedMetadata,
) -> RadioResult<()> {
    let nonce = rand::random::<u64>();

    let mut client =
        RadioClient::subscribe_with_metadata(channel, nonce, RadioClient::response_timeout("tor"))
            .await?;

    loop {
        let page = client.next_page().await?;

        let updates = client.take_metadata();

        if !updates.is_empty() {
            let mut timeline = metadata.lock();

            for update in updates {
                timeline.push(update);
            }
        }

        if sender.send(page.bytes().to_vec()).await.is_err() {
            return Ok(())
        }
    }
}

fn update_playback_state(state: &parking_lot::Mutex<RadioState>, playback: PlaybackState) {
    let mut state = state.lock();

    if state.playback == PlaybackState::Stopping {
        return
    }

    if playback == PlaybackState::Playing {
        if state.playback != PlaybackState::Playing {
            state.playing_since = Some(Instant::now());
        }
    } else {
        state.meter = Arc::new(AudioMeter::new());
        state.format = None;
        state.playing_since = None;
        state.metadata = Arc::new(parking_lot::Mutex::new(MetadataTimeline::default()));
    }

    state.playback = playback;
}

async fn play_connection(
    channel: ChannelPtr,
    player: &rodio::Player,
    shutdown: &channel::Receiver<()>,
    state: &parking_lot::Mutex<RadioState>,
) -> RadioResult<()> {
    let (page_tx, page_rx) = channel::bounded(PAGE_BUFFER);
    let (pcm_tx, pcm_rx) = channel::bounded(PCM_BUFFER);
    let (format_tx, format_rx) = channel::bounded(1);
    let metadata = Arc::new(parking_lot::Mutex::new(MetadataTimeline::default()));

    let received_metadata = metadata.clone();

    let decoder = thread::Builder::new()
        .name("radio-decoder".into())
        .spawn(move || decode_audio(page_rx, pcm_tx, format_tx))?;

    let connection = channel.clone();
    let pages = page_tx.clone();

    let receiver = smol::spawn(async move {
        let result = receive_audio(connection, pages.clone(), received_metadata).await;

        pages.close();

        result
    });

    let result: RadioResult<()> = async {
        let (channels, sample_rate) = future::race(
            async { Ok::<_, Box<dyn std::error::Error + Send + Sync>>(format_rx.recv().await?) },
            async {
                let _ = shutdown.recv().await;

                Err("Radio playback stopped".into())
            },
        )
        .await?;

        while pcm_rx.is_empty() {
            if shutdown.is_closed() || pcm_rx.is_closed() || channel.is_stopped() {
                return Err("Radio stopped before receiving audio".into())
            }

            Timer::after(Duration::from_millis(20)).await;
        }

        let meter = Arc::new(AudioMeter::new());
        let consumed_samples = Arc::new(AtomicU64::new(0));

        {
            let mut state = state.lock();

            state.meter = meter.clone();
            state.consumed_samples = consumed_samples.clone();
            state.metadata = metadata.clone();
            state.format = Some((channels.get(), sample_rate.get()));
        }

        player.append(RadioSource {
            receiver: pcm_rx.clone(),
            current: Vec::new().into_iter(),
            channels,
            sample_rate,
            silence_remaining: 0,
            meter,
            analyzer: AudioAnalyzer::new(sample_rate.get()),
            meter_silent: true,
            consumed_samples,
        });

        update_playback_state(state, PlaybackState::Playing);
        info!("Native radio playback started");

        future::race(
            async {
                let mut draining = None;

                loop {
                    if player.empty() {
                        return Err("Radio audio output ended".into())
                    }

                    // Allow queued samples to play, but never block a reconnect indefinitely.
                    if channel.is_stopped() || pcm_rx.is_closed() {
                        let started = draining.get_or_insert_with(Instant::now);

                        if started.elapsed() >= DRAIN_LIMIT {
                            return Err("Radio stream ended before output drained".into())
                        }
                    }

                    Timer::after(Duration::from_millis(100)).await;
                }
            },
            async {
                let _ = shutdown.recv().await;

                Ok(())
            },
        )
        .await
    }
    .await;

    let transport_closed = channel.is_stopped();
    let decoder_closed = pcm_rx.is_closed();

    player.stop();
    let received = receiver.cancel().await;
    page_tx.close();
    pcm_rx.close();
    channel.stop().await;

    let decoded = smol::unblock(move || decoder.join()).await;

    let Ok(decoded) = decoded else {
        return Err("Radio decoder thread panicked".into())
    };

    if shutdown.is_closed() {
        return Ok(())
    }

    if let Some(Err(err)) = received {
        return Err(format!("Radio receiver: {err}").into())
    }

    if let Err(err) = decoded {
        return Err(format!("Radio decoder: {err}").into())
    }

    if transport_closed {
        return Err("Native radio transport closed".into())
    }

    if decoder_closed {
        return Err("Radio decoder reached end of stream".into())
    }

    result
}

async fn run(
    executor: Arc<Executor<'static>>,
    endpoint: Url,
    datastore: String,
    player: &rodio::Player,
    shutdown: channel::Receiver<()>,
    state: &parking_lot::Mutex<RadioState>,
) -> RadioResult<()> {
    let endpoint = normalize_endpoint(&endpoint)?;

    let mut settings = tor_settings(datastore);

    settings.peers = vec![endpoint];
    settings.inbound_connections = 0;

    let p2p = P2p::new(settings, executor).await?;

    register_protocol(&p2p).await;

    let result: RadioResult<()> = async {
        p2p.clone().start().await?;

        while !shutdown.is_closed() {
            let connection = future::race(async { Some(wait_for_channel(&p2p).await) }, async {
                let _ = shutdown.recv().await;

                None
            })
            .await;

            let Some(connection) = connection else { break };

            info!("Connected to native radio station");

            let started = Instant::now();
            let outcome = play_connection(connection, player, &shutdown, state).await;

            if shutdown.is_closed() {
                break
            }

            if let Err(err) = outcome {
                warn!(
                    connected_ms = started.elapsed().as_millis() as u64,
                    "Native radio reconnecting: {err}"
                );
            }

            update_playback_state(state, PlaybackState::Reconnecting);

            future::race(
                async {
                    Timer::after(RETRY_DELAY).await;
                },
                async {
                    let _ = shutdown.recv().await;
                },
            )
            .await;
        }

        Ok(())
    }
    .await;

    p2p.stop().await;

    result
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaybackState {
    Stopped,
    Connecting,
    Playing,
    Reconnecting,
    Stopping,
    Failed,
}

impl PlaybackState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stopped => "STOPPED",
            Self::Connecting => "CONNECTING",
            Self::Playing => "PLAYING",
            Self::Reconnecting => "RECONNECTING",
            Self::Stopping => "STOPPING",
            Self::Failed => "CONNECTION FAILED",
        }
    }

    pub fn color(self) -> [f32; 4] {
        match self {
            Self::Stopped => [0.5, 0.5, 0.5, 1.],
            Self::Playing => [0., 0.94, 1., 1.],
            Self::Connecting | Self::Reconnecting | Self::Stopping => [1., 0.72, 0.25, 1.],
            Self::Failed => [1., 0.25, 0.25, 1.],
        }
    }
}

pub struct RadioController {
    state: Arc<parking_lot::Mutex<RadioState>>,
}

struct RadioState {
    shutdown: Option<channel::Sender<()>>,

    #[cfg(target_os = "android")]
    android_session: i32,

    #[cfg(target_os = "android")]
    android_ready: Option<std::sync::mpsc::SyncSender<()>>,

    #[cfg(target_os = "android")]
    android_focus_gain: f32,

    volume: f32,
    muted: bool,
    active: bool,
    playback: PlaybackState,
    meter: Arc<AudioMeter>,
    format: Option<(u16, u32)>,
    playing_since: Option<Instant>,
    consumed_samples: Arc<AtomicU64>,
    metadata: SharedMetadata,
}

impl RadioController {
    pub fn new() -> Self {
        Self {
            state: Arc::new(parking_lot::Mutex::new(RadioState {
                shutdown: None,

                #[cfg(target_os = "android")]
                android_session: 0,

                #[cfg(target_os = "android")]
                android_ready: None,

                #[cfg(target_os = "android")]
                android_focus_gain: 1.,

                volume: 0.5,
                muted: false,
                active: false,
                playback: PlaybackState::Stopped,
                meter: Arc::new(AudioMeter::new()),
                format: None,
                playing_since: None,
                consumed_samples: Arc::new(AtomicU64::new(0)),
                metadata: Arc::new(parking_lot::Mutex::new(MetadataTimeline::default())),
            })),
        }
    }

    pub fn visualizer_frame(&self) -> VisualizerFrame {
        let state = self.state.lock();

        if state.playback != PlaybackState::Playing || state.muted {
            return VisualizerFrame::default()
        }

        state.meter.snapshot()
    }

    pub fn audio_format(&self) -> Option<(u16, u32)> {
        self.state.lock().format
    }

    pub fn playback_position(&self) -> Option<u64> {
        let state = self.state.lock();

        if state.playback != PlaybackState::Playing {
            return None
        }

        let (channels, _) = state.format?;

        if channels == 0 {
            return None
        }

        let samples = state.consumed_samples.load(Ordering::Relaxed);

        Some(samples / u64::from(channels))
    }

    pub fn now_playing(&self) -> Option<RadioMetadata> {
        let (position, metadata) = {
            let state = self.state.lock();

            if state.playback != PlaybackState::Playing {
                return None
            }

            let (channels, _) = state.format?;

            if channels == 0 {
                return None
            }

            let samples = state.consumed_samples.load(Ordering::Relaxed);

            (samples / u64::from(channels), state.metadata.clone())
        };

        let mut timeline = metadata.lock();

        let mut current = timeline.advance(position)?;

        let elapsed =
            position.saturating_sub(current.position) / u64::from(community_radio::SAMPLE_RATE);

        current.elapsed = current.elapsed.saturating_add(elapsed).min(current.duration);

        Some(current)
    }

    #[cfg(target_os = "android")]
    pub(crate) fn android_metadata(&self, session: i32) -> String {
        let (playback, muted) = {
            let state = self.state.lock();

            if !state.active || state.android_session != session {
                return String::new()
            }

            (state.playback, state.muted)
        };

        let metadata = self.now_playing();

        let station = metadata
            .as_ref()
            .map(|value| value.station.as_str())
            .filter(|value| !value.is_empty())
            .unwrap_or("DarkFi Community Radio");

        let title = metadata
            .as_ref()
            .map(|value| value.title.as_str())
            .filter(|value| !value.is_empty())
            .unwrap_or_else(|| playback.label());

        let artist = metadata.as_ref().map(|value| value.artist.as_str()).unwrap_or_default();

        format!("{}\t{}\t{}\t{}\t{}", station, title, artist, playback.label(), u8::from(muted),)
    }

    pub fn listening_duration(&self) -> Duration {
        self.state.lock().playing_since.map(|started| started.elapsed()).unwrap_or_default()
    }

    pub fn is_active(&self) -> bool {
        self.state.lock().active
    }

    pub fn playback_state(&self) -> PlaybackState {
        self.state.lock().playback
    }

    pub fn is_muted(&self) -> bool {
        self.state.lock().muted
    }

    pub fn volume(&self) -> f32 {
        self.state.lock().volume
    }

    pub fn set_volume(&self, volume: f32) {
        if volume.is_finite() {
            self.state.lock().volume = volume.clamp(0., 1.);
        }
    }

    pub fn toggle_mute(&self) {
        let mut state = self.state.lock();

        state.muted = !state.muted;
    }

    #[cfg(target_os = "android")]
    pub(crate) fn android_command(&self, session: i32, command: i32) -> bool {
        let mut state = self.state.lock();

        if !state.active || session <= 0 || state.android_session != session {
            return false
        }

        if state.playback == PlaybackState::Stopping && command != 2 {
            return false
        }

        match command {
            0 => true,

            1 => match state.android_ready.take() {
                Some(sender) => sender.try_send(()).is_ok(),
                None => false,
            },

            2 => {
                state.android_ready = None;

                if let Some(shutdown) = state.shutdown.as_ref() {
                    shutdown.close();
                }

                state.playback = PlaybackState::Stopping;

                true
            }

            3 => {
                state.android_focus_gain = 1.;
                true
            }

            4 => {
                state.android_focus_gain = 0.;
                true
            }

            5 => {
                state.android_focus_gain = 0.25;
                true
            }

            6 => {
                state.muted = true;
                true
            }

            7 => {
                state.muted = false;
                true
            }

            _ => false,
        }
    }

    pub fn stop(&self) {
        let mut state = self.state.lock();

        #[cfg(target_os = "android")]
        {
            state.android_ready = None;
        }

        if let Some(shutdown) = state.shutdown.as_ref() {
            shutdown.close();

            state.playback = PlaybackState::Stopping;
        }
    }

    pub fn start(&self, executor: Arc<Executor<'static>>, endpoint: Url) -> RadioResult<()> {
        let endpoint = normalize_endpoint(&endpoint)?;
        let datastore = radio_datastore()?;

        let mut state = self.state.lock();

        if state.active {
            return Err("Radio playback is already active".into())
        }

        let (shutdown, receiver) = channel::bounded(1);

        let shared = self.state.clone();

        #[cfg(target_os = "android")]
        let (ready_sender, ready_receiver) = std::sync::mpsc::sync_channel::<()>(1);

        #[cfg(target_os = "android")]
        let session = state.android_session.checked_add(1).unwrap_or(1);

        thread::Builder::new().name("radio-playback".into()).spawn(move || {
            let result: RadioResult<()> = (|| {
                #[cfg(target_os = "android")]
                {
                    ready_receiver
                        .recv_timeout(Duration::from_secs(10))
                        .map_err(|_| io::Error::other("Android playback service unavailable"))?;
                }

                if receiver.is_closed() {
                    return Ok(())
                }

                playback_worker(executor, endpoint, datastore, receiver.clone(), &shared)
            })();

            if let Err(err) = &result {
                if !receiver.is_closed() {
                    warn!("Radio playback stopped: {err}");
                }
            }

            let mut state = shared.lock();

            state.playback = if receiver.is_closed() || result.is_ok() {
                PlaybackState::Stopped
            } else {
                PlaybackState::Failed
            };

            state.active = false;
            state.shutdown = None;
            state.meter = Arc::new(AudioMeter::new());
            state.format = None;
            state.playing_since = None;

            #[cfg(target_os = "android")]
            {
                state.android_ready = None;
            }
        })?;

        state.shutdown = Some(shutdown);
        state.active = true;
        state.playback = PlaybackState::Connecting;
        state.meter = Arc::new(AudioMeter::new());
        state.format = None;
        state.playing_since = None;

        #[cfg(target_os = "android")]
        {
            state.android_session = session;
            state.android_ready = Some(ready_sender);
            state.android_focus_gain = 1.;

            drop(state);

            if !crate::android::start_radio_playback(session) {
                self.android_command(session, 2);

                return Err("Could not start Android playback service".into())
            }
        }

        Ok(())
    }
}

impl Drop for RadioController {
    fn drop(&mut self) {
        self.stop();
    }
}

fn radio_directory() -> RadioResult<std::path::PathBuf> {
    #[cfg(target_os = "android")]
    let path = crate::android::get_appdata_path().join("radio");

    #[cfg(not(target_os = "android"))]
    let path = dirs::data_local_dir()
        .ok_or("Missing application data directory")?
        .join("darkfi/app/radio");

    std::fs::create_dir_all(&path)?;

    Ok(path)
}

fn radio_datastore() -> RadioResult<String> {
    let path = radio_directory()?.join("p2p");

    std::fs::create_dir_all(&path)?;

    path.into_os_string().into_string().map_err(|_| "Invalid radio datastore path".into())
}

pub fn validate_endpoint(endpoint: &str) -> RadioResult<Url> {
    let endpoint = Url::parse(endpoint.trim())?;

    Ok(normalize_endpoint(&endpoint)?)
}

pub fn load_endpoint() -> String {
    let result: RadioResult<Url> = (|| {
        let path = radio_directory()?.join("station");
        let endpoint = std::fs::read_to_string(path)?;

        validate_endpoint(&endpoint)
    })();

    match result {
        Ok(endpoint) => endpoint.to_string(),
        Err(_) => DEFAULT_ENDPOINT.into(),
    }
}

pub fn save_endpoint(endpoint: &Url) -> RadioResult<()> {
    let directory = radio_directory()?;
    let temporary = directory.join("station.tmp");
    let destination = directory.join("station");

    std::fs::write(&temporary, endpoint.as_str())?;
    std::fs::rename(temporary, destination)?;

    Ok(())
}

fn playback_worker(
    executor: Arc<Executor<'static>>,
    endpoint: Url,
    datastore: String,
    shutdown: channel::Receiver<()>,
    state: &parking_lot::Mutex<RadioState>,
) -> RadioResult<()> {
    #[cfg(target_os = "android")]
    crate::sfx::init_android_context_once();

    let output = rodio::DeviceSinkBuilder::open_default_sink()?;
    let player = rodio::Player::connect_new(output.mixer());

    future::block_on(async {
        let playback = run(executor, endpoint, datastore, &player, shutdown.clone(), state);

        let volume_control = async {
            loop {
                let volume = {
                    let state = state.lock();

                    #[cfg(target_os = "android")]
                    let focus_gain = state.android_focus_gain;

                    #[cfg(not(target_os = "android"))]
                    let focus_gain = 1.;

                    if state.muted {
                        0.
                    } else {
                        state.volume * focus_gain
                    }
                };

                player.set_volume(volume);

                Timer::after(Duration::from_millis(50)).await;
            }
        };

        future::race(playback, volume_control).await
    })
}
