use std::io;

use crate::{ogg::Page, stream::ListenerStream};

use super::message::{RadioStreamFrame, FRAME_AUDIO, FRAME_HEADER};

const MAX_HEADER_PAGES: usize = 16;

#[derive(Default)]
pub struct FrameDecoder {
    stream_id: Option<u32>,
    source_serial: Option<u32>,
    stream: Option<ListenerStream>,
    header_pages: usize,
    header_packets: usize,
    next_sequence: Option<u32>,
    audio_started: bool,
    ended: bool,
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

impl FrameDecoder {
    pub fn decode(&mut self, frame: &RadioStreamFrame) -> io::Result<Option<Page>> {
        frame.validate()?;

        let page = frame.payload.to_page()?;

        match frame.kind {
            FRAME_HEADER => self.header(frame.stream_id, &page),

            FRAME_AUDIO => self.audio(frame.stream_id, &page, frame.previous_granule),

            _ => Err(invalid("Unknown radio frame type")),
        }
    }

    fn header(&mut self, stream_id: u32, page: &Page) -> io::Result<Option<Page>> {
        if page.granule_position() != Some(0) || page.end() {
            return Err(invalid("Invalid header page"))
        }

        if page.beginning() {
            if self.stream_id == Some(stream_id) || page.sequence() != 0 || page.continued() {
                return Err(invalid("Invalid stream beginning"))
            }

            *self = Self {
                stream_id: Some(stream_id),
                source_serial: Some(page.serial()),
                stream: Some(ListenerStream::new(stream_id, page.serial())),
                next_sequence: Some(0),
                ..Self::default()
            };
        }

        if self.stream_id != Some(stream_id) ||
            self.source_serial != Some(page.serial()) ||
            self.audio_started ||
            self.ended ||
            self.header_pages >= MAX_HEADER_PAGES ||
            self.header_packets == 3
        {
            return Err(invalid("Unexpected stream header"))
        }

        if self.next_sequence != Some(page.sequence()) {
            return Err(invalid("Invalid header sequence"))
        }

        let packets = page.segments().iter().filter(|&&segment| segment < 255).count();

        let total = self.header_packets + packets;

        if total > 3 || (total == 3 && page.segments().last() == Some(&255)) {
            return Err(invalid("Invalid Vorbis header layout"))
        }

        let stream =
            self.stream.as_mut().ok_or_else(|| invalid("Missing stream initialization"))?;

        let rewritten = stream.header(page).map_err(io::Error::other)?;

        self.header_pages += 1;
        self.header_packets = total;
        self.next_sequence = Some(page.sequence().wrapping_add(1));

        Ok(Some(rewritten))
    }

    fn audio(
        &mut self,
        stream_id: u32,
        page: &Page,
        previous_granule: u64,
    ) -> io::Result<Option<Page>> {
        if self.stream_id != Some(stream_id) ||
            self.source_serial != Some(page.serial()) ||
            self.header_packets != 3 ||
            self.ended ||
            page.beginning()
        {
            return Err(invalid("Unexpected audio page"))
        }

        if self.audio_started && self.next_sequence != Some(page.sequence()) {
            return Err(invalid("Discontinuous audio sequence"))
        }

        if page.granule_position().is_some_and(|position| position < previous_granule) {
            return Err(invalid("Invalid audio position"))
        }

        let stream =
            self.stream.as_mut().ok_or_else(|| invalid("Missing stream initialization"))?;

        let rewritten = stream.audio(page, previous_granule).map_err(io::Error::other)?;

        self.audio_started = true;
        self.next_sequence = Some(page.sequence().wrapping_add(1));
        self.ended = page.end();

        Ok(rewritten)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::{ogg::PageReader, p2p::payload::PagePayload};

    fn frame(
        kind: u8,
        flags: u8,
        sequence: u32,
        position: u64,
        previous_granule: u64,
    ) -> RadioStreamFrame {
        let mut bytes = vec![0u8; 27];

        bytes[..4].copy_from_slice(b"OggS");
        bytes[5] = flags;
        bytes[6..14].copy_from_slice(&position.to_le_bytes());
        bytes[14..18].copy_from_slice(&42u32.to_le_bytes());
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

        let page = PageReader::new(bytes.as_slice()).next_page().unwrap().unwrap();

        RadioStreamFrame {
            stream_id: 1,
            kind,
            previous_granule,
            payload: PagePayload::from_page(&page).unwrap(),
        }
    }

    fn initialized() -> FrameDecoder {
        let mut decoder = FrameDecoder::default();

        decoder.decode(&frame(FRAME_HEADER, 0x02, 0, 0, 0)).unwrap();

        decoder.decode(&frame(FRAME_HEADER, 0, 1, 0, 0)).unwrap();

        decoder.decode(&frame(FRAME_HEADER, 0, 2, 0, 0)).unwrap();

        decoder
    }

    #[test]
    fn reconstructs_late_joining_stream() {
        let mut decoder = initialized();

        let page = decoder.decode(&frame(FRAME_AUDIO, 0, 100, 96000, 48000)).unwrap().unwrap();

        assert_eq!(page.serial(), 1);
        assert_eq!(page.sequence(), 3);
        assert_eq!(page.granule_position(), Some(48000));
    }

    #[test]
    fn rejects_audio_before_headers() {
        let mut decoder = FrameDecoder::default();

        assert!(decoder.decode(&frame(FRAME_AUDIO, 0, 3, 48000, 0)).is_err());
    }

    #[test]
    fn rejects_incomplete_headers() {
        let mut decoder = FrameDecoder::default();

        decoder.decode(&frame(FRAME_HEADER, 0x02, 0, 0, 0)).unwrap();

        assert!(decoder.decode(&frame(FRAME_AUDIO, 0, 3, 48000, 0)).is_err());
    }

    #[test]
    fn rejects_missing_audio_page() {
        let mut decoder = initialized();

        decoder.decode(&frame(FRAME_AUDIO, 0, 100, 48000, 0)).unwrap();

        assert!(decoder.decode(&frame(FRAME_AUDIO, 0, 102, 96000, 48000)).is_err());
    }

    #[test]
    fn rejects_duplicate_audio_page() {
        let mut decoder = initialized();

        let audio = frame(FRAME_AUDIO, 0, 100, 48000, 0);

        decoder.decode(&audio).unwrap();

        assert!(decoder.decode(&audio).is_err());
    }

    #[test]
    fn rejects_audio_after_end() {
        let mut decoder = initialized();

        decoder.decode(&frame(FRAME_AUDIO, 0x04, 100, 48000, 0)).unwrap();

        assert!(decoder.decode(&frame(FRAME_AUDIO, 0, 101, 96000, 48000)).is_err());
    }

    #[test]
    fn rejects_unknown_frame_type() {
        let mut decoder = initialized();

        assert!(decoder.decode(&frame(255, 0, 100, 48000, 0)).is_err());
    }

    #[test]
    fn rejects_unexpected_stream_id() {
        let mut decoder = initialized();

        let mut audio = frame(FRAME_AUDIO, 0, 100, 48000, 0);

        audio.stream_id = 2;

        assert!(decoder.decode(&audio).is_err());
    }
}
