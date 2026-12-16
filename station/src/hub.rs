use std::{
    collections::VecDeque,
    sync::{
        mpsc::{self, Receiver, SyncSender},
        Arc,
    },
};

use smol::channel::{
    self, Receiver as AsyncReceiver, Sender as AsyncSender, TrySendError as AsyncTrySendError,
};

use crate::{ogg::Page, SAMPLE_RATE};

const LISTENER_BUFFER: usize = 32;
const HISTORY_PAGES: usize = 256;
const HISTORY_SAMPLES: u64 = SAMPLE_RATE as u64 * 15;

pub type AudioPage = Arc<Page>;
pub type SharedHub = Arc<std::sync::Mutex<BroadcastHub>>;

#[derive(Clone)]
pub enum BroadcastEvent {
    Start { serial: u32, headers: Vec<AudioPage> },
    Audio { page: AudioPage, previous_granule: u64 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HubStatistics {
    pub subscribers: usize,
    pub http_subscribers: usize,
    pub native_subscribers: usize,
    pub peak_subscribers: usize,
    pub slow_subscriber_drops: u64,
    pub subscriber_rejections: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum SubscriptionError {
    #[error("Broadcast subscriber capacity reached")]
    CapacityReached,

    #[error("Unable to initialize broadcast subscription")]
    InitializationFailed,
}

#[derive(Default)]
pub struct BroadcastHub {
    current: Option<BroadcastEvent>,
    history: VecDeque<BroadcastEvent>,
    subscribers: Vec<SyncSender<BroadcastEvent>>,
    async_subscribers: Vec<AsyncSender<BroadcastEvent>>,
    serial: u32,
    #[cfg(feature = "p2p")]
    metadata: VecDeque<crate::p2p::message::RadioMetadata>,
    peak_subscribers: usize,
    slow_subscriber_drops: u64,
    subscriber_rejections: u64,
}

impl BroadcastHub {
    #[cfg(feature = "p2p")]
    pub fn publish_metadata(&mut self, mut metadata: crate::p2p::message::RadioMetadata) {
        const MAX_METADATA_HISTORY: usize = 4096;

        metadata.stream_id = self.serial;

        if let Some(previous) = self.metadata.back() {
            if previous.mode == metadata.mode &&
                previous.station == metadata.station &&
                previous.title == metadata.title &&
                previous.artist == metadata.artist &&
                previous.duration == metadata.duration &&
                metadata.mode == crate::p2p::metadata::MODE_STANDBY
            {
                return
            }

            if previous.position > metadata.position {
                return
            }

            if previous.position == metadata.position {
                self.metadata.pop_back();
            }
        }

        self.metadata.push_back(metadata);

        while self.metadata.len() > MAX_METADATA_HISTORY {
            self.metadata.pop_front();
        }
    }

    #[cfg(feature = "p2p")]
    pub fn metadata_at(
        &self,
        stream_id: u32,
        position: u64,
    ) -> Option<crate::p2p::message::RadioMetadata> {
        if stream_id != self.serial {
            return None
        }

        self.metadata.iter().rev().find(|metadata| metadata.position <= position).cloned().map(
            |mut metadata| {
                metadata.stream_id = stream_id;
                metadata
            },
        )
    }

    pub fn subscriber_count(&self) -> usize {
        self.sync_subscriber_count() + self.async_subscriber_count()
    }

    pub fn sync_subscriber_count(&self) -> usize {
        self.subscribers.len()
    }

    pub fn async_subscriber_count(&self) -> usize {
        self.async_subscribers.iter().filter(|subscriber| !subscriber.is_closed()).count()
    }

    pub fn subscribe_async(
        &mut self,
        capacity: usize,
    ) -> Result<AsyncReceiver<BroadcastEvent>, SubscriptionError> {
        self.async_subscribers.retain(|subscriber| !subscriber.is_closed());

        if self.async_subscriber_count() >= capacity {
            self.subscriber_rejections = self.subscriber_rejections.saturating_add(1);

            return Err(SubscriptionError::CapacityReached)
        }

        let (sender, receiver) = channel::bounded(LISTENER_BUFFER + HISTORY_PAGES + 1);

        if let Some(event) = &self.current {
            sender.try_send(event.clone()).map_err(|_| SubscriptionError::InitializationFailed)?;

            for event in &self.history {
                sender
                    .try_send(event.clone())
                    .map_err(|_| SubscriptionError::InitializationFailed)?;
            }
        }

        self.async_subscribers.push(sender);

        self.peak_subscribers = self.peak_subscribers.max(self.subscriber_count());

        Ok(receiver)
    }

    pub fn subscribe(
        &mut self,
        capacity: usize,
    ) -> Result<Receiver<BroadcastEvent>, SubscriptionError> {
        if self.sync_subscriber_count() >= capacity {
            self.subscriber_rejections = self.subscriber_rejections.saturating_add(1);

            return Err(SubscriptionError::CapacityReached)
        }

        let (sender, receiver) = mpsc::sync_channel(LISTENER_BUFFER + HISTORY_PAGES + 1);

        if let Some(event) = &self.current {
            sender.try_send(event.clone()).map_err(|_| SubscriptionError::InitializationFailed)?;

            for event in &self.history {
                sender
                    .try_send(event.clone())
                    .map_err(|_| SubscriptionError::InitializationFailed)?;
            }
        }

        self.subscribers.push(sender);

        self.peak_subscribers = self.peak_subscribers.max(self.subscriber_count());

        Ok(receiver)
    }

    fn publish(&mut self, event: BroadcastEvent) {
        if let BroadcastEvent::Audio { page, .. } = &event {
            self.history.push_back(event.clone());

            if let Some(position) = page.granule_position() {
                let cutoff = position.saturating_sub(HISTORY_SAMPLES);

                while let Some(BroadcastEvent::Audio { previous_granule, .. }) =
                    self.history.front()
                {
                    if *previous_granule >= cutoff {
                        break
                    }

                    self.history.pop_front();
                }
            }

            while self.history.len() > HISTORY_PAGES {
                self.history.pop_front();
            }
        }

        let mut slow_drops = 0u64;

        self.subscribers.retain(|subscriber| match subscriber.try_send(event.clone()) {
            Ok(()) => true,

            Err(mpsc::TrySendError::Full(_)) => {
                slow_drops += 1;
                false
            }

            Err(mpsc::TrySendError::Disconnected(_)) => false,
        });

        self.async_subscribers.retain(|subscriber| match subscriber.try_send(event.clone()) {
            Ok(()) => true,

            Err(AsyncTrySendError::Full(_)) => {
                slow_drops += 1;
                false
            }

            Err(AsyncTrySendError::Closed(_)) => false,
        });

        self.slow_subscriber_drops = self.slow_subscriber_drops.saturating_add(slow_drops);
    }

    pub fn start(&mut self, headers: Vec<AudioPage>) {
        self.history.clear();
        self.serial = self.serial.wrapping_add(1);

        let event = BroadcastEvent::Start { serial: self.serial, headers };

        self.current = Some(event.clone());
        self.publish(event);
    }

    pub fn publish_audio(&mut self, page: AudioPage, previous_granule: u64) {
        self.publish(BroadcastEvent::Audio { page, previous_granule });
    }

    pub fn finish(&mut self) {
        self.history.clear();
        #[cfg(feature = "p2p")]
        self.metadata.clear();
        self.current = None;
    }

    pub fn statistics(&self) -> HubStatistics {
        HubStatistics {
            subscribers: self.subscriber_count(),
            http_subscribers: self.sync_subscriber_count(),
            native_subscribers: self.async_subscriber_count(),
            peak_subscribers: self.peak_subscribers,
            slow_subscriber_drops: self.slow_subscriber_drops,
            subscriber_rejections: self.subscriber_rejections,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event() -> BroadcastEvent {
        BroadcastEvent::Start { serial: 1, headers: Vec::new() }
    }

    #[test]
    fn removes_disconnected_subscriber_without_slow_drop() {
        let mut hub = BroadcastHub::default();

        let receiver = hub.subscribe(10).unwrap();

        drop(receiver);

        hub.publish(event());

        let statistics = hub.statistics();

        assert_eq!(statistics.subscribers, 0);
        assert_eq!(statistics.slow_subscriber_drops, 0);
    }

    #[test]
    fn counts_slow_subscriber_drop() {
        let mut hub = BroadcastHub::default();

        let (sender, _receiver) = mpsc::sync_channel(1);

        assert!(sender.try_send(event()).is_ok());

        hub.subscribers.push(sender);

        hub.publish(event());

        let statistics = hub.statistics();

        assert_eq!(statistics.subscribers, 0);
        assert_eq!(statistics.slow_subscriber_drops, 1);
    }

    #[test]
    fn preserves_responsive_subscriber() {
        let mut hub = BroadcastHub::default();

        let receiver = hub.subscribe(10).unwrap();

        hub.publish(event());

        let statistics = hub.statistics();

        assert_eq!(statistics.subscribers, 1);
        assert_eq!(statistics.slow_subscriber_drops, 0);
        assert!(receiver.try_recv().is_ok());
    }

    #[test]
    fn enforces_subscriber_capacity() {
        let mut hub = BroadcastHub::default();

        let _first = hub.subscribe(2).unwrap();
        let _second = hub.subscribe(2).unwrap();

        assert!(matches!(hub.subscribe(2), Err(SubscriptionError::CapacityReached)));

        let statistics = hub.statistics();

        assert_eq!(statistics.subscribers, 2);
        assert_eq!(statistics.peak_subscribers, 2);
        assert_eq!(statistics.subscriber_rejections, 1);
    }

    #[test]
    fn replays_current_stream_to_new_subscriber() {
        let mut hub = BroadcastHub::default();

        hub.start(Vec::new());

        let receiver = hub.subscribe(10).unwrap();

        assert!(matches!(receiver.try_recv(), Ok(BroadcastEvent::Start { serial: 1, .. })));
    }

    #[test]
    fn clears_current_stream_after_finish() {
        let mut hub = BroadcastHub::default();

        hub.start(Vec::new());
        hub.finish();

        let receiver = hub.subscribe(10).unwrap();

        assert!(matches!(receiver.try_recv(), Err(mpsc::TryRecvError::Empty)));
    }

    #[test]
    fn reports_independent_transport_statistics() {
        let mut hub = BroadcastHub::default();

        let _http = hub.subscribe(2).unwrap();
        let native = hub.subscribe_async(2).unwrap();

        let statistics = hub.statistics();

        assert_eq!(statistics.subscribers, 2);
        assert_eq!(statistics.http_subscribers, 1);
        assert_eq!(statistics.native_subscribers, 1);

        drop(native);

        let statistics = hub.statistics();

        assert_eq!(statistics.subscribers, 1);
        assert_eq!(statistics.http_subscribers, 1);
        assert_eq!(statistics.native_subscribers, 0);
    }

    #[cfg(feature = "p2p")]
    fn metadata_at_position(position: u64, title: &str) -> crate::p2p::message::RadioMetadata {
        use crate::p2p::{
            message::RadioMetadata,
            metadata::{MetadataText, MODE_AUTODJ},
        };

        RadioMetadata {
            stream_id: 0,
            position,
            duration: 180,
            elapsed: 0,
            mode: MODE_AUTODJ,
            station: MetadataText::new("Test Radio").unwrap(),
            title: MetadataText::new(title).unwrap(),
            artist: MetadataText::default(),
        }
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn metadata_matches_historical_audio() {
        let mut hub = BroadcastHub::default();

        hub.start(Vec::new());

        hub.publish_metadata(metadata_at_position(0, "First track"));

        hub.publish_metadata(metadata_at_position(96000, "Second track"));

        assert_eq!(hub.metadata_at(1, 95999).unwrap().title.as_str(), "First track",);

        assert_eq!(hub.metadata_at(1, 96000).unwrap().title.as_str(), "Second track",);
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn metadata_rejects_unrelated_stream() {
        let mut hub = BroadcastHub::default();

        hub.start(Vec::new());

        hub.publish_metadata(metadata_at_position(0, "Track"));

        assert!(hub.metadata_at(2, 0).is_none());
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn metadata_clears_after_finish() {
        let mut hub = BroadcastHub::default();

        hub.start(Vec::new());

        hub.publish_metadata(metadata_at_position(0, "Track"));

        hub.finish();

        assert!(hub.metadata_at(1, 0).is_none());
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn metadata_history_is_bounded() {
        let mut hub = BroadcastHub::default();

        hub.start(Vec::new());

        for position in 0..5000 {
            hub.publish_metadata(metadata_at_position(position, "Track"));
        }

        assert_eq!(hub.metadata.len(), 4096);
    }

    #[cfg(feature = "p2p")]
    #[test]
    fn metadata_rejects_backward_positions() {
        let mut hub = BroadcastHub::default();

        hub.start(Vec::new());

        hub.publish_metadata(metadata_at_position(48000, "Current"));

        hub.publish_metadata(metadata_at_position(0, "Old"));

        assert!(hub.metadata_at(1, 0).is_none());

        assert_eq!(hub.metadata_at(1, 48000).unwrap().title.as_str(), "Current",);
    }
}
