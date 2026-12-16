use std::sync::Arc;

use async_trait::async_trait;
use smol::{channel, future, Executor};
use tracing::{debug, warn};

use darkfi::{
    net::{
        ChannelPtr, MessageSubscription, P2pPtr, ProtocolBase, ProtocolBasePtr,
        ProtocolJobsManager, ProtocolJobsManagerPtr,
    },
    Result,
};

use crate::hub::{BroadcastEvent, SubscriptionError};

use super::{
    encoder::FrameEncoder,
    message::{
        RadioMetadata, RadioPing, RadioPong, RadioStreamFrame, RadioSubscription,
        RadioSubscriptionStatus, FRAME_AUDIO, REASON_ALREADY_SUBSCRIBED, REASON_CAPACITY,
        REASON_INITIALIZATION, REASON_INVALID_ACTION, REASON_INVALID_NONCE, REASON_NONE,
        REASON_SLOW_SUBSCRIBER, REASON_UNAVAILABLE, SUBSCRIPTION_ACCEPTED, SUBSCRIPTION_REJECTED,
        SUBSCRIPTION_RELEASED, SUBSCRIPTION_START, SUBSCRIPTION_START_METADATA, SUBSCRIPTION_STOP,
    },
    station::RadioStation,
    transport::{disconnect, send},
};

const CONTROL_BUFFER: usize = 8;

fn enqueue_control(
    sender: &channel::Sender<Arc<RadioSubscription>>,
    request: Arc<RadioSubscription>,
) -> Result<bool> {
    match sender.try_send(request) {
        Ok(()) => Ok(true),

        Err(channel::TrySendError::Full(_)) => Err(darkfi::Error::ChannelStopped),

        Err(channel::TrySendError::Closed(_)) => Ok(false),
    }
}

struct ActiveSubscription {
    nonce: u64,
    receiver: channel::Receiver<BroadcastEvent>,
    encoder: FrameEncoder,
    metadata_enabled: bool,
    last_metadata: Option<RadioMetadata>,
}

enum SubscriptionEvent {
    Control(Arc<RadioSubscription>),
    Audio(BroadcastEvent),
    AudioClosed,
    ControlClosed,
}

pub struct ProtocolRadio {
    channel: ChannelPtr,
    ping_sub: MessageSubscription<RadioPing>,
    control_sub: MessageSubscription<RadioSubscription>,
    jobsman: ProtocolJobsManagerPtr,
    station: Option<RadioStation>,
}

impl ProtocolRadio {
    pub async fn init(
        channel: ChannelPtr,
        _: P2pPtr,
        station: Option<RadioStation>,
    ) -> Result<ProtocolBasePtr> {
        let subsystem = channel.message_subsystem();

        subsystem.add_dispatch::<RadioPing>().await;
        subsystem.add_dispatch::<RadioPong>().await;
        subsystem.add_dispatch::<RadioStreamFrame>().await;
        subsystem.add_dispatch::<RadioSubscription>().await;
        subsystem.add_dispatch::<RadioSubscriptionStatus>().await;
        subsystem.add_dispatch::<RadioMetadata>().await;

        let ping_sub = channel.subscribe_msg::<RadioPing>().await?;

        let control_sub = channel.subscribe_msg::<RadioSubscription>().await?;

        let jobsman = ProtocolJobsManager::new("ProtocolRadio", channel.clone());

        Ok(Arc::new(Self { channel, ping_sub, control_sub, jobsman, station }))
    }

    async fn handle_ping(self: Arc<Self>) -> Result<()> {
        loop {
            let ping = self.ping_sub.receive().await?;

            send(&self.channel, RadioPong { nonce: ping.nonce }).await?;
        }
    }

    async fn read_control(
        self: Arc<Self>,
        sender: channel::Sender<Arc<RadioSubscription>>,
    ) -> Result<()> {
        loop {
            let request = self.control_sub.receive().await?;

            match enqueue_control(&sender, request) {
                Ok(true) => {}

                Ok(false) => return Ok(()),

                Err(err) => {
                    warn!("Native radio control queue overflow");

                    disconnect(&self.channel);

                    return Err(err)
                }
            }
        }
    }

    async fn send_status(&self, nonce: u64, status: u8, reason: u8) -> Result<()> {
        send(&self.channel, RadioSubscriptionStatus { nonce, status, reason }).await
    }

    async fn process_control(
        &self,
        request: &RadioSubscription,
        active: &mut Option<ActiveSubscription>,
    ) -> Result<()> {
        match request.action {
            SUBSCRIPTION_START | SUBSCRIPTION_START_METADATA => {
                if active.is_some() {
                    return self
                        .send_status(
                            request.nonce,
                            SUBSCRIPTION_REJECTED,
                            REASON_ALREADY_SUBSCRIBED,
                        )
                        .await
                }

                let Some(station) = &self.station else {
                    return self
                        .send_status(request.nonce, SUBSCRIPTION_REJECTED, REASON_UNAVAILABLE)
                        .await
                };

                let receiver = match station.subscribe() {
                    Ok(receiver) => receiver,

                    Err(err) => {
                        let reason = match err {
                            SubscriptionError::CapacityReached => REASON_CAPACITY,

                            SubscriptionError::InitializationFailed => REASON_INITIALIZATION,
                        };

                        return self.send_status(request.nonce, SUBSCRIPTION_REJECTED, reason).await
                    }
                };

                *active = Some(ActiveSubscription {
                    nonce: request.nonce,
                    receiver,
                    encoder: FrameEncoder::default(),
                    metadata_enabled: request.action == SUBSCRIPTION_START_METADATA,
                    last_metadata: None,
                });

                self.send_status(request.nonce, SUBSCRIPTION_ACCEPTED, REASON_NONE).await?;

                debug!("Native radio subscription accepted");
            }

            SUBSCRIPTION_STOP => {
                if active.as_ref().map(|state| state.nonce) != Some(request.nonce) {
                    return self
                        .send_status(request.nonce, SUBSCRIPTION_REJECTED, REASON_INVALID_NONCE)
                        .await
                }

                *active = None;

                self.send_status(request.nonce, SUBSCRIPTION_RELEASED, REASON_NONE).await?;

                debug!("Native radio subscription released");
            }

            _ => {
                self.send_status(request.nonce, SUBSCRIPTION_REJECTED, REASON_INVALID_ACTION)
                    .await?;
            }
        }

        Ok(())
    }

    async fn handle_subscriptions(
        self: Arc<Self>,
        controls: channel::Receiver<Arc<RadioSubscription>>,
    ) -> Result<()> {
        let mut active: Option<ActiveSubscription> = None;

        loop {
            let event = match active.as_ref() {
                Some(state) if state.receiver.is_closed() => SubscriptionEvent::AudioClosed,

                Some(state) => {
                    future::race(
                        async {
                            match controls.recv().await {
                                Ok(request) => SubscriptionEvent::Control(request),

                                Err(_) => SubscriptionEvent::ControlClosed,
                            }
                        },
                        async {
                            match state.receiver.recv().await {
                                Ok(event) => SubscriptionEvent::Audio(event),

                                Err(_) => SubscriptionEvent::AudioClosed,
                            }
                        },
                    )
                    .await
                }

                None => match controls.recv().await {
                    Ok(request) => SubscriptionEvent::Control(request),

                    Err(_) => SubscriptionEvent::ControlClosed,
                },
            };

            match event {
                SubscriptionEvent::Control(request) => {
                    self.process_control(&request, &mut active).await?;
                }

                SubscriptionEvent::Audio(event) => {
                    let Some(state) = active.as_mut() else { continue };

                    let frames = match state.encoder.encode(&event) {
                        Ok(frames) => frames,

                        Err(err) => {
                            warn!("Native radio frame encoding failed: {err}");

                            let nonce = state.nonce;

                            active = None;

                            self.send_status(nonce, SUBSCRIPTION_RELEASED, REASON_INITIALIZATION)
                                .await?;

                            continue
                        }
                    };

                    for frame in frames {
                        if state.metadata_enabled && frame.kind == FRAME_AUDIO {
                            if let Some(station) = &self.station {
                                if let Some(metadata) =
                                    station.metadata_at(frame.stream_id, frame.previous_granule)
                                {
                                    if state.last_metadata.as_ref() != Some(&metadata) {
                                        send(&self.channel, metadata.clone()).await?;

                                        state.last_metadata = Some(metadata);
                                    }
                                }
                            }
                        }

                        send(&self.channel, frame).await?;
                    }
                }

                SubscriptionEvent::AudioClosed => {
                    if let Some(state) = active.take() {
                        let nonce = state.nonce;

                        drop(state);

                        self.send_status(nonce, SUBSCRIPTION_RELEASED, REASON_SLOW_SUBSCRIBER)
                            .await?;
                    }
                }

                SubscriptionEvent::ControlClosed => return Ok(()),
            }
        }
    }
}

#[async_trait]
impl ProtocolBase for ProtocolRadio {
    async fn start(self: Arc<Self>, executor: Arc<Executor<'_>>) -> Result<()> {
        self.jobsman.clone().start(executor.clone()).await?;

        let (sender, receiver) = channel::bounded(CONTROL_BUFFER);

        self.jobsman.spawn(self.clone().handle_ping(), executor.clone()).await;

        self.jobsman.spawn(self.clone().read_control(sender), executor.clone()).await;

        self.jobsman.spawn(self.clone().handle_subscriptions(receiver), executor).await;

        Ok(())
    }

    fn name(&self) -> &'static str {
        "ProtocolRadio"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(nonce: u64) -> Arc<RadioSubscription> {
        Arc::new(RadioSubscription { nonce, action: SUBSCRIPTION_START })
    }

    #[test]
    fn control_queue_rejects_overflow() {
        let (sender, receiver) = channel::bounded(CONTROL_BUFFER);

        for nonce in 0..CONTROL_BUFFER as u64 {
            assert!(enqueue_control(&sender, request(nonce)).unwrap());
        }

        assert!(matches!(
            enqueue_control(&sender, request(999)),
            Err(darkfi::Error::ChannelStopped)
        ));

        assert_eq!(receiver.len(), CONTROL_BUFFER);
    }

    #[test]
    fn control_queue_preserves_order() {
        let (sender, receiver) = channel::bounded(CONTROL_BUFFER);

        for nonce in 0..CONTROL_BUFFER as u64 {
            assert!(enqueue_control(&sender, request(nonce)).unwrap());
        }

        for nonce in 0..CONTROL_BUFFER as u64 {
            assert_eq!(receiver.try_recv().unwrap().nonce, nonce);
        }
    }

    #[test]
    fn control_queue_handles_closed_receiver() {
        let (sender, receiver) = channel::bounded(CONTROL_BUFFER);

        drop(receiver);

        assert!(!enqueue_control(&sender, request(1)).unwrap());
    }
}
