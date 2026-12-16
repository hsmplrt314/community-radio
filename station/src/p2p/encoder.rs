use std::io;

use crate::hub::BroadcastEvent;

use super::{
    message::{RadioStreamFrame, FRAME_AUDIO, FRAME_HEADER},
    payload::PagePayload,
};

const MAX_HEADER_PAGES: usize = 16;

#[derive(Default)]
pub struct FrameEncoder {
    stream_id: Option<u32>,
    source_serial: Option<u32>,
}

impl FrameEncoder {
    pub fn encode(&mut self, event: &BroadcastEvent) -> io::Result<Vec<RadioStreamFrame>> {
        match event {
            BroadcastEvent::Start { serial, headers } => {
                if headers.is_empty() || headers.len() > MAX_HEADER_PAGES {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Invalid stream header count",
                    ))
                }

                let source_serial = headers[0].serial();

                if !headers[0].beginning() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Missing beginning of stream",
                    ))
                }

                let mut frames = Vec::with_capacity(headers.len());

                for (index, page) in headers.iter().enumerate() {
                    if page.serial() != source_serial ||
                        page.granule_position() != Some(0) ||
                        page.end() ||
                        (index != 0 && page.beginning())
                    {
                        return Err(io::Error::new(
                            io::ErrorKind::InvalidData,
                            "Invalid stream header page",
                        ))
                    }

                    frames.push(RadioStreamFrame {
                        stream_id: *serial,
                        kind: FRAME_HEADER,
                        previous_granule: 0,
                        payload: PagePayload::from_page(page)?,
                    });
                }

                self.stream_id = Some(*serial);
                self.source_serial = Some(source_serial);

                Ok(frames)
            }

            BroadcastEvent::Audio { page, previous_granule } => {
                let stream_id = self.stream_id.ok_or_else(|| {
                    io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Audio received before stream headers",
                    )
                })?;

                if self.source_serial != Some(page.serial()) || page.beginning() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Unexpected audio stream",
                    ))
                }

                if page.granule_position().is_some_and(|position| position < *previous_granule) {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidData,
                        "Invalid audio granule position",
                    ))
                }

                let frame = RadioStreamFrame {
                    stream_id,
                    kind: FRAME_AUDIO,
                    previous_granule: *previous_granule,
                    payload: PagePayload::from_page(page)?,
                };

                if page.end() {
                    self.stream_id = None;
                    self.source_serial = None;
                }

                Ok(vec![frame])
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use std::sync::Arc;

    use crate::ogg::{Page, PageReader};

    fn page(flags: u8, serial: u32, sequence: u32, position: u64) -> Arc<Page> {
        let mut bytes = vec![0u8; 27];

        bytes[..4].copy_from_slice(b"OggS");
        bytes[5] = flags;
        bytes[6..14].copy_from_slice(&position.to_le_bytes());
        bytes[14..18].copy_from_slice(&serial.to_le_bytes());
        bytes[18..22].copy_from_slice(&sequence.to_le_bytes());

        bytes[26] = 1;
        bytes.push(5);
        bytes.extend_from_slice(b"audio");

        let mut crc = 0u32;

        for &byte in &bytes {
            crc ^= (byte as u32) << 24;

            for _ in 0..8 {
                crc = if crc & 0x80000000 != 0 { (crc << 1) ^ 0x04c11db7 } else { crc << 1 };
            }
        }

        bytes[22..26].copy_from_slice(&crc.to_le_bytes());

        Arc::new(PageReader::new(bytes.as_slice()).next_page().unwrap().unwrap())
    }

    fn start(stream_id: u32, source_serial: u32) -> BroadcastEvent {
        BroadcastEvent::Start {
            serial: stream_id,
            headers: vec![page(0x02, source_serial, 0, 0), page(0, source_serial, 1, 0)],
        }
    }

    #[test]
    fn encodes_headers_in_order() {
        let mut encoder = FrameEncoder::default();

        let frames = encoder.encode(&start(1, 42)).unwrap();

        assert_eq!(frames.len(), 2);

        for (index, frame) in frames.iter().enumerate() {
            assert_eq!(frame.stream_id, 1);
            assert_eq!(frame.kind, FRAME_HEADER);
            assert_eq!(frame.previous_granule, 0);

            let decoded = frame.payload.to_page().unwrap();

            assert_eq!(decoded.serial(), 42);
            assert_eq!(decoded.sequence(), index as u32);
        }
    }

    #[test]
    fn preserves_original_audio_page() {
        let mut encoder = FrameEncoder::default();

        encoder.encode(&start(1, 42)).unwrap();

        let original = page(0, 42, 2, 96000);

        let frames = encoder
            .encode(&BroadcastEvent::Audio { page: original.clone(), previous_granule: 48000 })
            .unwrap();

        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].stream_id, 1);
        assert_eq!(frames[0].kind, FRAME_AUDIO);
        assert_eq!(frames[0].previous_granule, 48000);

        assert_eq!(frames[0].payload.bytes(), original.bytes());
    }

    #[test]
    fn rejects_audio_before_headers() {
        let mut encoder = FrameEncoder::default();

        assert!(encoder
            .encode(&BroadcastEvent::Audio { page: page(0, 42, 2, 48000), previous_granule: 0 })
            .is_err());
    }

    #[test]
    fn rejects_empty_headers() {
        let mut encoder = FrameEncoder::default();

        assert!(encoder.encode(&BroadcastEvent::Start { serial: 1, headers: Vec::new() }).is_err());
    }

    #[test]
    fn rejects_unexpected_source_serial() {
        let mut encoder = FrameEncoder::default();

        encoder.encode(&start(1, 42)).unwrap();

        assert!(encoder
            .encode(&BroadcastEvent::Audio { page: page(0, 43, 2, 48000), previous_granule: 0 })
            .is_err());
    }

    #[test]
    fn replaces_stream_generation() {
        let mut encoder = FrameEncoder::default();

        encoder.encode(&start(1, 42)).unwrap();
        encoder.encode(&start(2, 43)).unwrap();

        let frames = encoder
            .encode(&BroadcastEvent::Audio { page: page(0, 43, 2, 48000), previous_granule: 0 })
            .unwrap();

        assert_eq!(frames[0].stream_id, 2);
    }

    #[test]
    fn resets_after_end_of_stream() {
        let mut encoder = FrameEncoder::default();

        encoder.encode(&start(1, 42)).unwrap();

        encoder
            .encode(&BroadcastEvent::Audio { page: page(0x04, 42, 2, 48000), previous_granule: 0 })
            .unwrap();

        assert!(encoder
            .encode(&BroadcastEvent::Audio { page: page(0, 42, 3, 96000), previous_granule: 48000 })
            .is_err());
    }

    #[test]
    fn rejects_invalid_granule_position() {
        let mut encoder = FrameEncoder::default();

        encoder.encode(&start(1, 42)).unwrap();

        assert!(encoder
            .encode(&BroadcastEvent::Audio { page: page(0, 42, 2, 48000), previous_granule: 96000 })
            .is_err());
    }
}
