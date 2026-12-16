use std::{
    io,
    net::SocketAddr,
    sync::Arc,
    thread::{self, JoinHandle},
    time::Duration,
};

use darkfi::net::P2p;
use smol::{channel, future, Executor, Timer};
use tracing::{info, warn};
use url::Url;

use super::{local_settings, register_station_protocol, station::RadioStation};
use crate::hub::SharedHub;

const RETRY_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Debug, Clone, Copy)]
pub struct NativeConfig {
    pub bind: SocketAddr,
    pub max_listeners: usize,
    pub max_connections: usize,
}

impl NativeConfig {
    pub fn validate(&self) -> io::Result<()> {
        if !self.bind.ip().is_loopback() || self.bind.port() == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Native radio requires a nonzero loopback endpoint",
            ))
        }

        if self.max_listeners == 0 || self.max_connections <= self.max_listeners {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Native connection capacity must exceed listener capacity",
            ))
        }

        Ok(())
    }
}

pub struct NativeService {
    shutdown: channel::Sender<()>,
    worker: Option<JoinHandle<()>>,
}

impl NativeService {
    pub fn start(config: NativeConfig, hub: SharedHub) -> io::Result<Self> {
        config.validate()?;

        let (shutdown, receiver) = channel::bounded(1);

        let worker = thread::Builder::new().name("radio-native".into()).spawn(move || {
            let executor = Arc::new(Executor::new());

            future::block_on(executor.run(async {
                while !receiver.is_closed() {
                    let result = run(executor.clone(), config, hub.clone(), receiver.clone()).await;

                    if receiver.is_closed() {
                        break
                    }

                    match result {
                        Ok(()) => warn!("Native radio service stopped unexpectedly"),

                        Err(err) => warn!("Native radio service failed: {err}"),
                    }

                    info!("Retrying native radio service in five seconds");

                    future::race(
                        async {
                            let _ = receiver.recv().await;
                        },
                        async {
                            Timer::after(RETRY_INTERVAL).await;
                        },
                    )
                    .await;
                }
            }));
        })?;

        Ok(Self { shutdown, worker: Some(worker) })
    }

    pub fn stop(mut self) {
        self.shutdown.close();

        if let Some(worker) = self.worker.take() {
            if worker.join().is_err() {
                warn!("Native radio worker terminated unexpectedly");
            }
        }
    }
}

impl Drop for NativeService {
    fn drop(&mut self) {
        self.shutdown.close();

        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

async fn run(
    executor: Arc<Executor<'static>>,
    config: NativeConfig,
    hub: SharedHub,
    shutdown: channel::Receiver<()>,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut settings = local_settings();

    settings.inbound_addrs = vec![Url::parse(&format!("tcp://{}", config.bind))?];
    settings.inbound_connections = config.max_connections;

    let station = RadioStation::new(hub, config.max_listeners);

    let p2p = P2p::new(settings, executor).await?;

    register_station_protocol(&p2p, Some(station)).await;

    let result = p2p.clone().start().await;

    if result.is_ok() {
        info!(
            address = %config.bind,
            max_listeners = config.max_listeners,
            max_connections = config.max_connections,
            "Native radio service started"
        );

        let _ = shutdown.recv().await;
    }

    p2p.stop().await;

    result?;

    info!("Native radio service stopped");

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn config() -> NativeConfig {
        NativeConfig {
            bind: "127.0.0.1:19080".parse().unwrap(),
            max_listeners: 8,
            max_connections: 16,
        }
    }

    #[test]
    fn accepts_loopback_configuration() {
        assert!(config().validate().is_ok());
    }

    #[test]
    fn rejects_public_binding() {
        let mut config = config();

        config.bind = "0.0.0.0:19080".parse().unwrap();

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_zero_port() {
        let mut config = config();

        config.bind.set_port(0);

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_zero_listener_capacity() {
        let mut config = config();

        config.max_listeners = 0;

        assert!(config.validate().is_err());
    }

    #[test]
    fn rejects_insufficient_connection_capacity() {
        let mut config = config();

        config.max_connections = config.max_listeners;

        assert!(config.validate().is_err());
    }
}
