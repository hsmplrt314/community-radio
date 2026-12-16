use std::collections::VecDeque;

use community_radio::p2p::message::RadioMetadata;

const MAX_PENDING_METADATA: usize = 128;

#[derive(Default)]
pub(super) struct MetadataTimeline {
    stream_id: Option<u32>,
    pending: VecDeque<RadioMetadata>,
    current: Option<RadioMetadata>,
}

impl MetadataTimeline {
    pub(super) fn push(&mut self, metadata: RadioMetadata) {
        if metadata.validate().is_err() {
            return
        }

        if self.stream_id != Some(metadata.stream_id) {
            self.pending.clear();
            self.current = None;
            self.stream_id = Some(metadata.stream_id);
        }

        if self.current.as_ref().is_some_and(|current| current.position > metadata.position) {
            return
        }

        if let Some(previous) = self.pending.back() {
            if previous.position > metadata.position {
                return
            }

            if previous.position == metadata.position {
                self.pending.pop_back();
            }
        }

        if self.pending.len() >= MAX_PENDING_METADATA {
            self.pending.pop_front();
        }

        self.pending.push_back(metadata);
    }

    pub(super) fn advance(&mut self, position: u64) -> Option<RadioMetadata> {
        while self.pending.front().is_some_and(|metadata| metadata.position <= position) {
            self.current = self.pending.pop_front();
        }

        self.current.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use community_radio::p2p::metadata::{MetadataText, MODE_AUTODJ};

    fn metadata(position: u64, title: &str) -> RadioMetadata {
        RadioMetadata {
            stream_id: 1,
            position,
            duration: 180,
            elapsed: 0,
            mode: MODE_AUTODJ,
            station: MetadataText::new("DRK RADIO").unwrap(),
            title: MetadataText::new(title).unwrap(),
            artist: MetadataText::default(),
        }
    }

    #[test]
    fn waits_for_playback_position() {
        let mut timeline = MetadataTimeline::default();

        timeline.push(metadata(48000, "First track"));

        assert!(timeline.advance(47999).is_none());

        assert_eq!(timeline.advance(48000).unwrap().title.as_str(), "First track",);
    }

    #[test]
    fn preserves_current_track_until_transition() {
        let mut timeline = MetadataTimeline::default();

        timeline.push(metadata(0, "First track"));
        timeline.push(metadata(96000, "Second track"));

        assert_eq!(timeline.advance(95999).unwrap().title.as_str(), "First track",);

        assert_eq!(timeline.advance(96000).unwrap().title.as_str(), "Second track",);
    }

    #[test]
    fn rejects_backward_metadata() {
        let mut timeline = MetadataTimeline::default();

        timeline.push(metadata(48000, "Current track"));
        timeline.push(metadata(0, "Old track"));

        assert!(timeline.advance(0).is_none());

        assert_eq!(timeline.advance(48000).unwrap().title.as_str(), "Current track",);
    }

    #[test]
    fn replaces_metadata_at_same_position() {
        let mut timeline = MetadataTimeline::default();

        timeline.push(metadata(0, "Original"));
        timeline.push(metadata(0, "Replacement"));

        assert_eq!(timeline.advance(0).unwrap().title.as_str(), "Replacement",);
    }

    #[test]
    fn bounds_pending_metadata() {
        let mut timeline = MetadataTimeline::default();

        for position in 0..1000 {
            timeline.push(metadata(position, "Track"));
        }

        assert_eq!(timeline.pending.len(), MAX_PENDING_METADATA,);
    }

    #[test]
    fn clears_previous_stream_metadata() {
        let mut timeline = MetadataTimeline::default();

        timeline.push(metadata(0, "Old stream"));
        timeline.advance(0);

        let mut next = metadata(48000, "New stream");
        next.stream_id = 2;

        timeline.push(next);

        assert!(timeline.advance(0).is_none());
    }
}
