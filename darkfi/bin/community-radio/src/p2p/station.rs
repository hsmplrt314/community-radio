use smol::channel::Receiver;

use crate::hub::{BroadcastEvent, SubscriptionError};

pub use crate::hub::SharedHub;

#[derive(Clone)]
pub struct RadioStation {
    hub: SharedHub,
    capacity: usize,
}

impl RadioStation {
    pub fn new(hub: SharedHub, capacity: usize) -> Self {
        Self { hub, capacity }
    }

    pub fn subscribe(&self) -> Result<Receiver<BroadcastEvent>, SubscriptionError> {
        self.hub
            .lock()
            .map_err(|_| SubscriptionError::InitializationFailed)?
            .subscribe_async(self.capacity)
    }

    pub fn metadata_at(
        &self,
        stream_id: u32,
        position: u64,
    ) -> Option<super::message::RadioMetadata> {
        self.hub.lock().ok()?.metadata_at(stream_id, position)
    }

    pub fn subscriber_count(&self) -> usize {
        self.hub.lock().unwrap_or_else(|err| err.into_inner()).async_subscriber_count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::{Arc, Mutex};

    use crate::hub::BroadcastHub;

    #[test]
    fn station_shares_broadcast_hub() {
        let hub = Arc::new(Mutex::new(BroadcastHub::default()));

        let station = RadioStation::new(hub.clone(), 2);

        let _receiver = station.subscribe().unwrap();

        assert_eq!(station.subscriber_count(), 1);
        assert_eq!(hub.lock().unwrap().subscriber_count(), 1);
    }

    #[test]
    fn station_enforces_capacity() {
        let hub = Arc::new(Mutex::new(BroadcastHub::default()));

        let station = RadioStation::new(hub, 1);

        let _receiver = station.subscribe().unwrap();

        assert!(matches!(station.subscribe(), Err(SubscriptionError::CapacityReached)));
    }

    #[test]
    fn station_releases_disconnected_subscriber() {
        let hub = Arc::new(Mutex::new(BroadcastHub::default()));

        let station = RadioStation::new(hub, 1);

        let receiver = station.subscribe().unwrap();

        drop(receiver);

        assert_eq!(station.subscriber_count(), 0);
        assert!(station.subscribe().is_ok());
    }

    #[test]
    fn station_clones_share_capacity() {
        let hub = Arc::new(Mutex::new(BroadcastHub::default()));

        let first = RadioStation::new(hub, 1);
        let second = first.clone();

        let _receiver = first.subscribe().unwrap();

        assert!(second.subscribe().is_err());
    }

    #[test]
    fn station_rejects_zero_capacity() {
        let hub = Arc::new(Mutex::new(BroadcastHub::default()));

        let station = RadioStation::new(hub, 0);

        assert!(station.subscribe().is_err());
    }
}
