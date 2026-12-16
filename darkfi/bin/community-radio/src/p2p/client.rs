use std::{io, sync::Arc, time::Duration};

use darkfi::net::{ChannelPtr, MessageSubscription};

use smol::{channel, future, Task, Timer};
use tracing::warn;

use crate::ogg::Page;

use super::{
    decoder::FrameDecoder,
    message::{
        RadioMetadata, RadioStreamFrame, RadioSubscription, RadioSubscriptionStatus, FRAME_AUDIO,
        REASON_INVALID_ACTION, REASON_NONE, SUBSCRIPTION_ACCEPTED, SUBSCRIPTION_REJECTED,
        SUBSCRIPTION_RELEASED, SUBSCRIPTION_START, SUBSCRIPTION_START_METADATA, SUBSCRIPTION_STOP,
    },
    transport::{disconnect, send},
};

pub type ClientResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

const RESPONSE_TIMEOUT: u64 = 5;
const TOR_RESPONSE_TIMEOUT: u64 = 30;
const AUDIO_BUFFER: usize = 512;
const METADATA_BUFFER: usize = 64;

pub struct RadioClient {
    channel: ChannelPtr,
    frames: channel::Receiver<Arc<RadioStreamFrame>>,
    statuses: MessageSubscription<RadioSubscriptionStatus>,
    reader: Option<Task<()>>,
    metadata_reader: Option<Task<()>>,
    metadata: channel::Receiver<Arc<RadioMetadata>>,
    origin: Option<u64>,
    decoder: FrameDecoder,
    nonce: u64,
    response_timeout: u64,
}

async fn receive_frames(
    connection: ChannelPtr,
    subscription: MessageSubscription<RadioStreamFrame>,
    sender: channel::Sender<Arc<RadioStreamFrame>>,
) {
    while let Ok(frame) = subscription.receive().await {
        match sender.try_send(frame) {
            Ok(()) => {}

            Err(channel::TrySendError::Full(_)) => {
                warn!("Native radio audio queue overflow");

                disconnect(&connection);

                break
            }

            Err(channel::TrySendError::Closed(_)) => break,
        }
    }

    sender.close();

    subscription.unsubscribe().await;
}

async fn receive_metadata(
    connection: ChannelPtr,
    subscription: MessageSubscription<RadioMetadata>,
    sender: channel::Sender<Arc<RadioMetadata>>,
) {
    while let Ok(metadata) = subscription.receive().await {
        if metadata.validate().is_err() {
            warn!("Invalid native radio metadata");

            disconnect(&connection);

            break
        }

        match sender.try_send(metadata) {
            Ok(()) => {}

            Err(channel::TrySendError::Full(_)) => {
                warn!("Native radio metadata queue overflow");

                disconnect(&connection);

                break
            }

            Err(channel::TrySendError::Closed(_)) => break,
        }
    }

    sender.close();

    subscription.unsubscribe().await;
}

impl RadioClient {
    pub async fn subscribe(channel: ChannelPtr, nonce: u64) -> ClientResult<Self> {
        Self::subscribe_with_timeout(channel, nonce, RESPONSE_TIMEOUT).await
    }

    pub async fn subscribe_with_timeout(
        channel: ChannelPtr,
        nonce: u64,
        response_timeout: u64,
    ) -> ClientResult<Self> {
        Self::subscribe_inner(channel, nonce, response_timeout, false).await
    }

    pub async fn subscribe_with_metadata(
        channel: ChannelPtr,
        nonce: u64,
        response_timeout: u64,
    ) -> ClientResult<Self> {
        Self::subscribe_inner(channel, nonce, response_timeout, true).await
    }

    async fn subscribe_inner(
        channel: ChannelPtr,
        nonce: u64,
        response_timeout: u64,
        request_metadata: bool,
    ) -> ClientResult<Self> {
        if response_timeout == 0 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Invalid radio response timeout",
            )
            .into())
        }

        let subscription = channel.subscribe_msg::<RadioStreamFrame>().await?;

        let statuses = match channel.subscribe_msg::<RadioSubscriptionStatus>().await {
            Ok(statuses) => statuses,

            Err(err) => {
                subscription.unsubscribe().await;

                return Err(err.into())
            }
        };

        let (sender, frames) = channel::bounded(AUDIO_BUFFER);

        let reader = smol::spawn(receive_frames(channel.clone(), subscription, sender));

        let (metadata_sender, metadata) = channel::bounded(METADATA_BUFFER);

        let metadata_reader = if request_metadata {
            match channel.subscribe_msg::<RadioMetadata>().await {
                Ok(subscription) => Some(smol::spawn(receive_metadata(
                    channel.clone(),
                    subscription,
                    metadata_sender,
                ))),

                Err(err) => {
                    channel.stop().await;

                    reader.await;
                    statuses.unsubscribe().await;

                    return Err(err.into())
                }
            }
        } else {
            None
        };

        let result: ClientResult<()> = async {
            let action =
                if request_metadata { SUBSCRIPTION_START_METADATA } else { SUBSCRIPTION_START };

            send(&channel, RadioSubscription { nonce, action }).await?;

            let mut response = statuses.receive_with_timeout(response_timeout).await?;

            if request_metadata &&
                response.nonce == nonce &&
                response.status == SUBSCRIPTION_REJECTED &&
                response.reason == REASON_INVALID_ACTION
            {
                send(&channel, RadioSubscription { nonce, action: SUBSCRIPTION_START }).await?;

                response = statuses.receive_with_timeout(response_timeout).await?;
            }

            if response.nonce != nonce ||
                response.status != SUBSCRIPTION_ACCEPTED ||
                response.reason != REASON_NONE
            {
                return Err(io::Error::other(format!(
                    "Radio subscription failed: status={}, reason={}",
                    response.status, response.reason,
                ))
                .into())
            }

            Ok(())
        }
        .await;

        if let Err(err) = result {
            channel.stop().await;

            reader.await;

            if let Some(reader) = metadata_reader {
                reader.await;
            }

            statuses.unsubscribe().await;

            return Err(err)
        }

        Ok(Self {
            channel,
            frames,
            statuses,
            reader: Some(reader),
            metadata_reader,
            metadata,
            origin: None,
            decoder: FrameDecoder::default(),
            nonce,
            response_timeout,
        })
    }

    pub async fn next_page(&mut self) -> ClientResult<Page> {
        loop {
            if self.channel.is_stopped() || self.frames.is_closed() {
                return Err(io::Error::other("Native radio connection closed").into())
            }

            let frame = future::race(
                async {
                    self.frames
                        .recv()
                        .await
                        .map_err(|_| io::Error::other("Native radio audio receiver closed"))
                },
                async {
                    Timer::after(Duration::from_secs(self.response_timeout)).await;

                    Err(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "Native radio audio reception timed out",
                    ))
                },
            )
            .await;

            let frame = match frame {
                Ok(frame) => frame,

                Err(err) => {
                    disconnect(&self.channel);

                    return Err(err.into())
                }
            };

            match self.decoder.decode(&frame) {
                Ok(Some(page)) => {
                    if frame.kind == FRAME_AUDIO && self.origin.is_none() {
                        self.origin = Some(frame.previous_granule);
                    }

                    return Ok(page)
                }

                Ok(None) => {}

                Err(err) => {
                    disconnect(&self.channel);

                    return Err(err.into())
                }
            }
        }
    }

    pub fn take_metadata(&self) -> Vec<RadioMetadata> {
        let Some(origin) = self.origin else { return Vec::new() };

        let mut updates = Vec::new();

        while let Ok(metadata) = self.metadata.try_recv() {
            let mut metadata = metadata.as_ref().clone();

            let skipped = origin.saturating_sub(metadata.position);

            metadata.elapsed = metadata
                .elapsed
                .saturating_add(skipped / u64::from(crate::SAMPLE_RATE))
                .min(metadata.duration);

            metadata.position = metadata.position.saturating_sub(origin);

            updates.push(metadata);
        }

        updates
    }

    pub async fn unsubscribe(mut self) -> ClientResult<()> {
        let result: ClientResult<()> = async {
            send(&self.channel, RadioSubscription { nonce: self.nonce, action: SUBSCRIPTION_STOP })
                .await?;

            let response = self.statuses.receive_with_timeout(self.response_timeout).await?;

            if response.nonce != self.nonce ||
                response.status != SUBSCRIPTION_RELEASED ||
                response.reason != REASON_NONE
            {
                return Err(io::Error::other("Invalid radio unsubscribe response").into())
            }

            Ok(())
        }
        .await;

        self.channel.stop().await;

        if let Some(reader) = self.reader.take() {
            reader.await;
        }

        self.metadata.close();

        if let Some(reader) = self.metadata_reader.take() {
            reader.await;
        }

        self.statuses.unsubscribe().await;

        result
    }

    pub fn response_timeout(scheme: &str) -> u64 {
        match scheme {
            "tor" | "tor+tls" => TOR_RESPONSE_TIMEOUT,
            _ => RESPONSE_TIMEOUT,
        }
    }
}

impl Drop for RadioClient {
    fn drop(&mut self) {
        self.frames.close();
        self.metadata.close();

        disconnect(&self.channel);
    }
}
