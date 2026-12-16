use std::{future::Future, time::Duration};

use darkfi::{
    net::{ChannelPtr, Message},
    Error, Result,
};

use smol::{future, Timer};
use tracing::warn;

const SEND_TIMEOUT: Duration = Duration::from_secs(5);

pub(crate) fn disconnect(channel: &ChannelPtr) {
    let channel = channel.clone();

    smol::spawn(async move {
        channel.stop().await;
    })
    .detach();
}

struct SendGuard<F: FnOnce()> {
    cleanup: Option<F>,
}

impl<F: FnOnce()> Drop for SendGuard<F> {
    fn drop(&mut self) {
        if let Some(cleanup) = self.cleanup.take() {
            cleanup();
        }
    }
}

async fn guarded_send<F, C>(operation: F, timeout: Duration, cleanup: C) -> Result<()>
where
    F: Future<Output = Result<()>>,
    C: FnOnce(),
{
    let mut guard = SendGuard { cleanup: Some(cleanup) };

    let result = future::race(operation, async {
        Timer::after(timeout).await;

        warn!("Native radio send deadline exceeded");

        Err(Error::ChannelStopped)
    })
    .await;

    if result.is_ok() {
        guard.cleanup = None;
    }

    result
}

pub(crate) async fn send<M>(channel: &ChannelPtr, message: M) -> Result<()>
where
    M: Message + Send + Sync + 'static,
{
    let connection = channel.clone();

    guarded_send(
        async move { smol::spawn(async move { connection.send(&message).await }).await },
        SEND_TIMEOUT,
        || {
            if !channel.is_stopped() {
                disconnect(channel);
            }
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn successful_send_does_not_disconnect() {
        let cleaned = Cell::new(false);

        let result = smol::block_on(guarded_send(async { Ok(()) }, Duration::from_secs(1), || {
            cleaned.set(true)
        }));

        assert!(result.is_ok());
        assert!(!cleaned.get());
    }

    #[test]
    fn failed_send_requests_disconnect() {
        let cleaned = Cell::new(false);

        let result = smol::block_on(guarded_send(
            async { Err(Error::ChannelStopped) },
            Duration::from_secs(1),
            || cleaned.set(true),
        ));

        assert!(result.is_err());
        assert!(cleaned.get());
    }

    #[test]
    fn timed_out_send_requests_disconnect() {
        let cleaned = Cell::new(false);

        let result = smol::block_on(guarded_send(
            std::future::pending::<Result<()>>(),
            Duration::from_millis(20),
            || cleaned.set(true),
        ));

        assert!(matches!(result, Err(Error::ChannelStopped)));
        assert!(cleaned.get());
    }

    #[test]
    fn cancelled_send_requests_disconnect() {
        let cleaned = Cell::new(false);

        smol::block_on(async {
            future::race(
                async {
                    let _ = guarded_send(
                        std::future::pending::<Result<()>>(),
                        Duration::from_secs(60),
                        || cleaned.set(true),
                    )
                    .await;
                },
                async {
                    Timer::after(Duration::from_millis(20)).await;
                },
            )
            .await;
        });

        assert!(cleaned.get());
    }
}
