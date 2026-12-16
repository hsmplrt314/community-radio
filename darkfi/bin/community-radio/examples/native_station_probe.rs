#[cfg(not(feature = "p2p"))]
fn main() {
    eprintln!("This example requires --features p2p");
}

#[cfg(feature = "p2p")]
mod native {
    use std::{
        fs::File,
        io::BufReader,
        net::SocketAddr,
        path::{Path, PathBuf},
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };

    use community_radio::{
        audio::SAMPLE_RATE,
        hub::BroadcastHub,
        ogg::PageReader,
        p2p::{
            local_settings, register_station_protocol,
            station::{RadioStation, SharedHub},
        },
    };

    use darkfi::net::P2p;
    use smol::{future, Executor, Timer};
    use tracing::info;
    use url::Url;

    type ProbeResult<T> = Result<T, Box<dyn std::error::Error>>;

    async fn broadcast_recording(path: &Path, hub: &SharedHub) -> ProbeResult<()> {
        let file = File::open(path)?;
        let mut reader = PageReader::new(BufReader::new(file));

        let mut headers = Vec::new();
        let mut packets = 0usize;

        while packets < 3 {
            let page = reader.next_page()?.ok_or("Missing Vorbis headers")?;

            packets += page.segments().iter().filter(|&&segment| segment < 255).count();

            if packets > 3 || headers.len() >= 16 {
                return Err("Invalid Vorbis header layout".into())
            }

            headers.push(Arc::new(page));
        }

        let source_serial = headers[0].serial();

        hub.lock().unwrap().start(headers);

        let started = Instant::now();

        let mut previous_granule = 0u64;
        let mut audio_pages = 0usize;
        let mut ended = false;

        while let Some(page) = reader.next_page()? {
            if page.serial() != source_serial {
                return Err("Unexpected logical stream".into())
            }

            let previous = previous_granule;

            if let Some(position) = page.granule_position() {
                if position < previous_granule {
                    return Err("Invalid granule position".into())
                }

                previous_granule = position;
            }

            let target = Duration::from_secs_f64(previous_granule as f64 / SAMPLE_RATE as f64);

            if let Some(delay) = target.checked_sub(started.elapsed()) {
                Timer::after(delay).await;
            }

            ended = page.end();

            hub.lock().unwrap().publish_audio(Arc::new(page), previous);

            audio_pages += 1;

            if ended {
                break
            }
        }

        if !ended || audio_pages == 0 {
            return Err("Incomplete audio recording".into())
        }

        hub.lock().unwrap().finish();

        info!(audio_pages, duration = started.elapsed().as_secs_f64(), "Recording completed");

        Ok(())
    }

    async fn run(
        executor: Arc<Executor<'static>>,
        path: PathBuf,
        address: SocketAddr,
        datastore: Option<String>,
    ) -> ProbeResult<()> {
        let hub = Arc::new(Mutex::new(BroadcastHub::default()));

        let radio = RadioStation::new(hub.clone(), 8);

        let (mut settings, scheme) = match datastore {
            Some(datastore) => {
                #[cfg(feature = "p2p-tor")]
                {
                    (community_radio::p2p::tor_settings(datastore), "tor")
                }

                #[cfg(not(feature = "p2p-tor"))]
                {
                    let _ = datastore;

                    return Err("Tor requires --features p2p-tor".into())
                }
            }

            None => (local_settings(), "tcp"),
        };

        settings.inbound_addrs = vec![Url::parse(&format!("{scheme}://{address}"))?];

        let p2p = P2p::new(settings, executor).await?;

        register_station_protocol(&p2p, Some(radio.clone())).await;

        let result: ProbeResult<()> = async {
            p2p.clone().start().await?;

            info!(%address, scheme, "Native radio station started");
            info!("Waiting for native listeners");

            while radio.subscriber_count() == 0 {
                Timer::after(Duration::from_millis(100)).await;
            }

            info!("Native listener connected");

            loop {
                info!(file = %path.display(), "Broadcasting recording");

                broadcast_recording(&path, &hub).await?;
            }
        }
        .await;

        p2p.stop().await;

        result
    }

    pub fn main() -> ProbeResult<()> {
        tracing_subscriber::fmt().with_target(false).with_writer(std::io::stderr).init();

        let mut args = std::env::args_os().skip(1);

        let path = PathBuf::from(args.next().ok_or("Missing audio recording")?).canonicalize()?;

        let address: SocketAddr = args
            .next()
            .unwrap_or_else(|| "127.0.0.1:19080".into())
            .into_string()
            .map_err(|_| "Invalid address encoding")?
            .parse()?;

        let datastore = args
            .next()
            .map(|path| path.into_string().map_err(|_| "Invalid datastore path"))
            .transpose()?;
        if args.next().is_some() {
            return Err("Unexpected arguments".into())
        }

        if !address.ip().is_loopback() {
            return Err("Native probe requires a loopback address".into())
        }

        let executor = Arc::new(Executor::new());

        future::block_on(executor.run(run(executor.clone(), path, address, datastore)))
    }
}

#[cfg(feature = "p2p")]
fn main() -> Result<(), Box<dyn std::error::Error>> {
    native::main()
}
