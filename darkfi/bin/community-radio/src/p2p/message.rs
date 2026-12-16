use darkfi::{
    impl_p2p_message,
    net::{metering::MeteringConfiguration, Message},
    util::time::NanoTimestamp,
};

use super::{
    metadata::{
        MetadataText, MAX_METADATA_TEXT_BYTES, MODE_AUTODJ, MODE_COMMUNITY, MODE_IDENT,
        MODE_STANDBY,
    },
    payload::{PagePayload, MAX_PAGE_BYTES},
};
use darkfi_serial::{async_trait, SerialDecodable, SerialEncodable};

pub const CONTROL_METERING: MeteringConfiguration = MeteringConfiguration {
    threshold: 20,
    sleep_step: 100,
    expiry_time: NanoTimestamp::from_secs(10),
};

#[derive(Debug, Clone, PartialEq, Eq, SerialEncodable, SerialDecodable)]
pub struct RadioPing {
    pub nonce: u64,
}

impl_p2p_message!(RadioPing, "radioping", 8, 1, CONTROL_METERING);

#[derive(Debug, Clone, PartialEq, Eq, SerialEncodable, SerialDecodable)]
pub struct RadioPong {
    pub nonce: u64,
}

impl_p2p_message!(RadioPong, "radiopong", 8, 1, CONTROL_METERING);

pub const AUDIO_METERING: MeteringConfiguration = MeteringConfiguration {
    threshold: 512,
    sleep_step: 10,
    expiry_time: NanoTimestamp::from_secs(10),
};

pub const FRAME_HEADER: u8 = 0;
pub const FRAME_AUDIO: u8 = 1;

pub const MAX_STREAM_FRAME_BYTES: u64 = (4 + 1 + 8 + 2 + MAX_PAGE_BYTES) as u64;

#[derive(Debug, Clone, PartialEq, Eq, SerialEncodable, SerialDecodable)]
pub struct RadioStreamFrame {
    pub stream_id: u32,
    pub kind: u8,
    pub previous_granule: u64,
    pub payload: PagePayload,
}

impl_p2p_message!(RadioStreamFrame, "radioframe", MAX_STREAM_FRAME_BYTES, 1, AUDIO_METERING);

impl RadioStreamFrame {
    pub fn validate(&self) -> std::io::Result<()> {
        match self.kind {
            FRAME_HEADER if self.previous_granule == 0 => Ok(()),

            FRAME_AUDIO => Ok(()),

            _ => Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Invalid radio stream frame",
            )),
        }
    }
}

pub const SUBSCRIPTION_START: u8 = 1;
pub const SUBSCRIPTION_STOP: u8 = 2;
pub const SUBSCRIPTION_START_METADATA: u8 = 3;

pub const SUBSCRIPTION_ACCEPTED: u8 = 1;
pub const SUBSCRIPTION_RELEASED: u8 = 2;
pub const SUBSCRIPTION_REJECTED: u8 = 3;

pub const REASON_NONE: u8 = 0;
pub const REASON_UNAVAILABLE: u8 = 1;
pub const REASON_CAPACITY: u8 = 2;
pub const REASON_INITIALIZATION: u8 = 3;
pub const REASON_ALREADY_SUBSCRIBED: u8 = 4;
pub const REASON_INVALID_NONCE: u8 = 5;
pub const REASON_INVALID_ACTION: u8 = 6;
pub const REASON_SLOW_SUBSCRIBER: u8 = 7;

#[derive(Debug, Clone, PartialEq, Eq, SerialEncodable, SerialDecodable)]
pub struct RadioSubscription {
    pub nonce: u64,
    pub action: u8,
}

impl_p2p_message!(RadioSubscription, "radiosubscription", 9, 1, CONTROL_METERING);

#[derive(Debug, Clone, PartialEq, Eq, SerialEncodable, SerialDecodable)]
pub struct RadioSubscriptionStatus {
    pub nonce: u64,
    pub status: u8,
    pub reason: u8,
}

impl_p2p_message!(RadioSubscriptionStatus, "radiosubstatus", 10, 1, CONTROL_METERING);

pub const MAX_METADATA_BYTES: u64 = (4 + 8 + 8 + 8 + 1 + 3 * (2 + MAX_METADATA_TEXT_BYTES)) as u64;

#[derive(Debug, Clone, PartialEq, Eq, SerialEncodable, SerialDecodable)]
pub struct RadioMetadata {
    pub stream_id: u32,
    pub position: u64,
    pub duration: u64,
    pub elapsed: u64,
    pub mode: u8,
    pub station: MetadataText,
    pub title: MetadataText,
    pub artist: MetadataText,
}

impl_p2p_message!(RadioMetadata, "radiometadata", MAX_METADATA_BYTES, 1, CONTROL_METERING);

impl RadioMetadata {
    pub fn validate(&self) -> std::io::Result<()> {
        if !matches!(self.mode, MODE_STANDBY | MODE_COMMUNITY | MODE_AUTODJ | MODE_IDENT) ||
            self.station.as_str().is_empty() ||
            self.elapsed > self.duration
        {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "Invalid radio metadata",
            ))
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use darkfi_serial::{deserialize, serialize};

    #[test]
    fn ping_serialization_roundtrip() {
        let original = RadioPing { nonce: 0x123456789abcdef0 };

        let encoded = serialize(&original);

        assert_eq!(encoded.len(), 8);

        let decoded: RadioPing = deserialize(&encoded).unwrap();

        assert_eq!(original, decoded);
    }

    #[test]
    fn pong_serialization_roundtrip() {
        let original = RadioPong { nonce: u64::MAX };

        let encoded = serialize(&original);

        assert_eq!(encoded.len(), 8);

        let decoded: RadioPong = deserialize(&encoded).unwrap();

        assert_eq!(original, decoded);
    }

    #[test]
    fn rejects_truncated_ping() {
        assert!(deserialize::<RadioPing>(&[0; 7]).is_err());
    }

    #[test]
    fn rejects_truncated_pong() {
        assert!(deserialize::<RadioPong>(&[0; 7]).is_err());
    }

    #[test]
    fn defines_distinct_bounded_messages() {
        assert_ne!(RadioPing::NAME, RadioPong::NAME);

        assert_eq!(RadioPing::MAX_BYTES, 8);
        assert_eq!(RadioPong::MAX_BYTES, 8);

        assert_eq!(RadioPing::METERING_SCORE, 1);
        assert_eq!(RadioPong::METERING_SCORE, 1);
    }

    #[test]
    fn stream_frame_has_bounded_wire_size() {
        assert_eq!(RadioStreamFrame::MAX_BYTES, 65_322);
    }

    #[test]
    fn ordered_subscription_control_roundtrip() {
        for action in [SUBSCRIPTION_START, SUBSCRIPTION_STOP] {
            let original = RadioSubscription { nonce: 42, action };

            let encoded = serialize(&original);

            assert_eq!(encoded.len(), 9);

            assert_eq!(deserialize::<RadioSubscription>(&encoded).unwrap(), original);
        }
    }

    #[test]
    fn subscription_status_roundtrip() {
        for (status, reason) in [
            (SUBSCRIPTION_ACCEPTED, REASON_NONE),
            (SUBSCRIPTION_RELEASED, REASON_NONE),
            (SUBSCRIPTION_REJECTED, REASON_CAPACITY),
        ] {
            let original = RadioSubscriptionStatus { nonce: 42, status, reason };

            let encoded = serialize(&original);

            assert_eq!(encoded.len(), 10);

            assert_eq!(deserialize::<RadioSubscriptionStatus>(&encoded).unwrap(), original);
        }
    }

    #[test]
    fn subscription_control_has_bounded_wire_size() {
        assert_eq!(RadioSubscription::MAX_BYTES, 9);
        assert_eq!(RadioSubscriptionStatus::MAX_BYTES, 10);

        assert!(deserialize::<RadioSubscription>(&[0; 8]).is_err());

        assert!(deserialize::<RadioSubscriptionStatus>(&[0; 9]).is_err());
    }

    fn metadata_message() -> RadioMetadata {
        RadioMetadata {
            stream_id: 1,
            position: 48000,
            duration: 180,
            elapsed: 1,
            mode: MODE_AUTODJ,
            station: MetadataText::new("DRK RADIO").unwrap(),
            title: MetadataText::new("Track title").unwrap(),
            artist: MetadataText::new("Artist").unwrap(),
        }
    }

    #[test]
    fn metadata_serialization_roundtrip() {
        let original = metadata_message();

        let encoded = serialize(&original);

        let decoded: RadioMetadata = deserialize(&encoded).unwrap();

        assert_eq!(original, decoded);
        assert!(decoded.validate().is_ok());
    }

    #[test]
    fn metadata_has_bounded_wire_size() {
        assert_eq!(RadioMetadata::MAX_BYTES, 803);
    }

    #[test]
    fn metadata_rejects_invalid_mode() {
        let mut metadata = metadata_message();

        metadata.mode = 255;

        assert!(metadata.validate().is_err());
    }

    #[test]
    fn metadata_rejects_invalid_elapsed() {
        let mut metadata = metadata_message();

        metadata.elapsed = metadata.duration + 1;

        assert!(metadata.validate().is_err());
    }

    #[test]
    fn metadata_requires_station_name() {
        let mut metadata = metadata_message();

        metadata.station = MetadataText::default();

        assert!(metadata.validate().is_err());
    }

    #[test]
    fn metadata_subscription_preserves_wire_format() {
        let request = RadioSubscription { nonce: 42, action: SUBSCRIPTION_START_METADATA };

        let encoded = serialize(&request);

        assert_eq!(encoded.len(), 9);

        assert_eq!(deserialize::<RadioSubscription>(&encoded).unwrap(), request,);
    }
}
