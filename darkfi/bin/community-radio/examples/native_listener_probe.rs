#[cfg(not(feature = "p2p"))]
fn main() {
    eprintln!("This example requires --features p2p");
}

#[cfg(feature = "p2p")]
mod native {
    use std::{
        io::{self, Write},
        net::SocketAddr,
        sync::Arc,
        time::Duration,
    };

    use community_radio::p2p::{client::RadioClient, local_settings, register_protocol};

    use darkfi::net::{ChannelPtr, P2p, P2pPtr};
    use smol::{future, Executor, Timer};
    use tracing::{info, warn};
    use url::Url;

    type ProbeResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;
    const RETRY_DELAY: Duration = Duration::from_secs(2);

    async fn wait_for_channel(p2p: &P2pPtr, timeout: Duration) -> ProbeResult<ChannelPtr> {
        let started = std::time::Instant::now();

        while started.elapsed() < timeout {
            if let Some(channel) =
                p2p.hosts().channels().into_iter().find(|channel| !channel.is_stopped())
            {
                return Ok(channel)
            }

            Timer::after(Duration::from_millis(100)).await;
        }

        Err("Timed out connecting to native radio station".into())
    }

    async fn listen(channel: ChannelPtr, response_timeout: u64) -> ProbeResult<()> {
        let nonce = fastrand::u64(..);

        let mut client =
            RadioClient::subscribe_with_timeout(channel.clone(), nonce, response_timeout).await?;

        info!("Native radio subscription accepted");

        let mut pages = 0u64;

        loop {
            let page = match client.next_page().await {
                Ok(page) => page,

                Err(err) => {
                    channel.stop().await;

                    return Err(err)
                }
            };

            let written = smol::unblock(move || {
                let mut output = io::stdout().lock();

                output.write_all(page.bytes())?;
                output.flush()
            })
            .await;

            match written {
                Ok(()) => {}

                Err(err) if err.kind() == io::ErrorKind::BrokenPipe => {
                    let _ = client.unsubscribe().await;

                    return Ok(())
                }

                Err(err) => {
                    channel.stop().await;

                    return Err(err.into())
                }
            }

            pages += 1;

            if pages == 1 {
                info!("Receiving native radio audio");
            }
        }
    }

    async fn run(
        executor: Arc<Executor<'static>>,
        address: Url,
        datastore: Option<String>,
    ) -> ProbeResult<()> {
        let (mut settings, timeout) = match address.scheme() {
            "tcp" => {
                if datastore.is_some() {
                    return Err("TCP does not require a Tor datastore".into())
                }

                (local_settings(), Duration::from_secs(10))
            }

            "tor" => {
                #[cfg(feature = "p2p-tor")]
                {
                    let datastore = datastore.ok_or("Missing Tor datastore")?;

                    (community_radio::p2p::tor_settings(datastore), Duration::from_secs(180))
                }

                #[cfg(not(feature = "p2p-tor"))]
                {
                    return Err("Tor requires --features p2p-tor".into())
                }
            }

            _ => return Err("Unsupported radio transport".into()),
        };

        settings.peers = vec![address.clone()];
        settings.inbound_connections = 0;

        let p2p = P2p::new(settings, executor).await?;

        register_protocol(&p2p).await;

        let response_timeout = RadioClient::response_timeout(address.scheme());

        let result: ProbeResult<()> = async {
            p2p.clone().start().await?;

            loop {
                let channel = match wait_for_channel(&p2p, timeout).await {
                    Ok(channel) => channel,

                    Err(err) => {
                        warn!(%err, "Waiting for native radio station");

                        Timer::after(RETRY_DELAY).await;

                        continue
                    }
                };

                info!(%address, "Connected to native radio station");

                match listen(channel, response_timeout).await {
                    Ok(()) => return Ok(()),

                    Err(err) => {
                        if err.downcast_ref::<io::Error>().is_some_and(|err| {
                            !matches!(
                                err.kind(),
                                io::ErrorKind::TimedOut |
                                    io::ErrorKind::ConnectionReset |
                                    io::ErrorKind::ConnectionAborted |
                                    io::ErrorKind::NotConnected |
                                    io::ErrorKind::UnexpectedEof |
                                    io::ErrorKind::InvalidData |
                                    io::ErrorKind::Other
                            )
                        }) {
                            return Err(err)
                        }

                        warn!(%err, "Native radio disconnected; waiting for reconnection");
                    }
                }

                Timer::after(RETRY_DELAY).await;
            }
        }
        .await;

        p2p.stop().await;

        result
    }

    pub fn main() -> ProbeResult<()> {
        tracing_subscriber::fmt().with_target(false).with_writer(std::io::stderr).init();

        let mut args = std::env::args().skip(1);

        let endpoint = args.next().unwrap_or_else(|| "127.0.0.1:19080".into());

        let datastore = args.next();

        if args.next().is_some() {
            return Err("Unexpected arguments".into())
        }

        let address = if let Ok(socket) = endpoint.parse::<SocketAddr>() {
            Url::parse(&format!("tcp://{socket}"))?
        } else {
            Url::parse(&endpoint)?
        };

        #[cfg(feature = "p2p-tor")]
        let address = if address.scheme() == "tor" {
            community_radio::p2p::onion::normalize_endpoint(&address)?
        } else {
            address
        };

        if !address.username().is_empty() ||
            address.password().is_some() ||
            address.query().is_some() ||
            address.fragment().is_some() ||
            !matches!(address.path(), "" | "/")
        {
            return Err("Invalid radio endpoint".into())
        }

        let host = address.host_str().ok_or("Missing station host")?;

        if address.port().filter(|port| *port != 0).is_none() {
            return Err("Missing or invalid station port".into())
        }

        match address.scheme() {
            "tcp" => {
                let ip = host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .parse::<std::net::IpAddr>()?;

                if !ip.is_loopback() {
                    return Err("TCP probe requires a loopback address".into())
                }
            }

            "tor" =>
            {
                #[cfg(not(feature = "p2p-tor"))]
                return Err("Tor requires --features p2p-tor".into())
            }

            _ => return Err("Unsupported radio transport".into()),
        }

        let executor = Arc::new(Executor::new());

        future::block_on(executor.run(run(executor.clone(), address, datastore)))
    }
}

#[cfg(feature = "p2p")]
fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    native::main()
}
