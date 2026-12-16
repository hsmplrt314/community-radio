use std::io::{self, Read};

use thiserror::Error;

const HEADER_SIZE: usize = 27;
const CAPTURE_PATTERN: &[u8; 4] = b"OggS";

#[derive(Debug, Error)]
pub enum OggError {
    #[error("Ogg I/O error: {0}")]
    Io(#[from] io::Error),

    #[error("Invalid Ogg capture pattern")]
    InvalidCapturePattern,

    #[error("Unsupported Ogg version")]
    InvalidVersion,

    #[error("Invalid Ogg page flags")]
    InvalidFlags,

    #[error("Invalid Ogg page checksum")]
    InvalidChecksum,
}

pub type Result<T> = std::result::Result<T, OggError>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page {
    bytes: Vec<u8>,
}

impl Page {
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub fn continued(&self) -> bool {
        self.bytes[5] & 0x01 != 0
    }

    pub fn beginning(&self) -> bool {
        self.bytes[5] & 0x02 != 0
    }

    pub fn end(&self) -> bool {
        self.bytes[5] & 0x04 != 0
    }

    pub fn granule_position(&self) -> Option<u64> {
        let position = u64::from_le_bytes(self.bytes[6..14].try_into().unwrap());

        if position == u64::MAX {
            None
        } else {
            Some(position)
        }
    }

    pub fn serial(&self) -> u32 {
        u32::from_le_bytes(self.bytes[14..18].try_into().unwrap())
    }

    pub fn sequence(&self) -> u32 {
        u32::from_le_bytes(self.bytes[18..22].try_into().unwrap())
    }

    pub fn segments(&self) -> &[u8] {
        let count = self.bytes[26] as usize;

        &self.bytes[HEADER_SIZE..HEADER_SIZE + count]
    }

    pub fn body(&self) -> &[u8] {
        let count = self.bytes[26] as usize;

        &self.bytes[HEADER_SIZE + count..]
    }

    pub fn rewrite(&self, serial: u32, sequence: u32, position: Option<u64>) -> Self {
        let mut bytes = self.bytes.clone();

        bytes[6..14].copy_from_slice(&position.unwrap_or(u64::MAX).to_le_bytes());

        bytes[14..18].copy_from_slice(&serial.to_le_bytes());
        bytes[18..22].copy_from_slice(&sequence.to_le_bytes());

        let crc = checksum(&bytes);

        bytes[22..26].copy_from_slice(&crc.to_le_bytes());

        Self { bytes }
    }

    pub fn end_of_stream(&self) -> Option<Self> {
        if self.granule_position().is_none() ||
            self.segments().last().is_none_or(|&size| size == 255)
        {
            return None
        }

        let mut bytes = self.bytes.clone();

        bytes[5] |= 0x04;

        let crc = checksum(&bytes);

        bytes[22..26].copy_from_slice(&crc.to_le_bytes());

        Some(Self { bytes })
    }
}

pub struct PageReader<R> {
    reader: R,
}

impl<R: Read> PageReader<R> {
    pub fn new(reader: R) -> Self {
        Self { reader }
    }

    pub fn next_page(&mut self) -> Result<Option<Page>> {
        let mut header = [0u8; HEADER_SIZE];

        loop {
            match self.reader.read(&mut header[..1]) {
                Ok(0) => return Ok(None),
                Ok(_) => break,
                Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                Err(err) => return Err(err.into()),
            }
        }

        self.reader.read_exact(&mut header[1..])?;

        if &header[..4] != CAPTURE_PATTERN {
            return Err(OggError::InvalidCapturePattern)
        }

        if header[4] != 0 {
            return Err(OggError::InvalidVersion)
        }

        if header[5] & !0x07 != 0 {
            return Err(OggError::InvalidFlags)
        }

        let segment_count = header[26] as usize;
        let mut segments = vec![0u8; segment_count];

        self.reader.read_exact(&mut segments)?;

        let body_size: usize = segments.iter().map(|&size| size as usize).sum();

        let mut bytes = Vec::with_capacity(HEADER_SIZE + segment_count + body_size);

        bytes.extend_from_slice(&header);
        bytes.extend_from_slice(&segments);

        let body_offset = bytes.len();

        bytes.resize(body_offset + body_size, 0);

        self.reader.read_exact(&mut bytes[body_offset..])?;

        let expected = u32::from_le_bytes(header[22..26].try_into().unwrap());

        if checksum(&bytes) != expected {
            return Err(OggError::InvalidChecksum)
        }

        Ok(Some(Page { bytes }))
    }
}

fn checksum(bytes: &[u8]) -> u32 {
    let mut crc = 0u32;

    for (index, &byte) in bytes.iter().enumerate() {
        let byte = if (22..26).contains(&index) { 0 } else { byte };

        crc ^= (byte as u32) << 24;

        for _ in 0..8 {
            if crc & 0x80000000 != 0 {
                crc = (crc << 1) ^ 0x04c11db7;
            } else {
                crc <<= 1;
            }
        }
    }

    crc
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(flags: u8, position: u64, sequence: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; HEADER_SIZE];

        bytes[..4].copy_from_slice(CAPTURE_PATTERN);
        bytes[5] = flags;
        bytes[6..14].copy_from_slice(&position.to_le_bytes());
        bytes[14..18].copy_from_slice(&42u32.to_le_bytes());
        bytes[18..22].copy_from_slice(&sequence.to_le_bytes());
        bytes[26] = 1;

        bytes.push(5);
        bytes.extend_from_slice(b"audio");

        let crc = checksum(&bytes);

        bytes[22..26].copy_from_slice(&crc.to_le_bytes());

        bytes
    }

    #[test]
    fn reads_complete_page() {
        let input = page(0, 48000, 1);
        let mut reader = PageReader::new(input.as_slice());

        let parsed = reader.next_page().unwrap().unwrap();

        assert_eq!(parsed.bytes(), input);
        assert_eq!(parsed.body(), b"audio");
        assert_eq!(parsed.segments(), &[5]);
    }

    #[test]
    fn reads_granule_position() {
        let input = page(0, 96000, 1);
        let mut reader = PageReader::new(input.as_slice());

        assert_eq!(reader.next_page().unwrap().unwrap().granule_position(), Some(96000));
    }

    #[test]
    fn handles_unknown_granule_position() {
        let input = page(0, u64::MAX, 1);
        let mut reader = PageReader::new(input.as_slice());

        assert_eq!(reader.next_page().unwrap().unwrap().granule_position(), None);
    }

    #[test]
    fn reads_stream_serial() {
        let input = page(0, 0, 0);
        let mut reader = PageReader::new(input.as_slice());

        assert_eq!(reader.next_page().unwrap().unwrap().serial(), 42);
    }

    #[test]
    fn reads_page_sequence() {
        let input = page(0, 0, 7);
        let mut reader = PageReader::new(input.as_slice());

        assert_eq!(reader.next_page().unwrap().unwrap().sequence(), 7);
    }

    #[test]
    fn detects_beginning_of_stream() {
        let input = page(0x02, 0, 0);
        let mut reader = PageReader::new(input.as_slice());

        let parsed = reader.next_page().unwrap().unwrap();

        assert!(parsed.beginning());
        assert!(!parsed.end());
    }

    #[test]
    fn detects_end_of_stream() {
        let input = page(0x04, 48000, 1);
        let mut reader = PageReader::new(input.as_slice());

        assert!(reader.next_page().unwrap().unwrap().end());
    }

    #[test]
    fn detects_continued_packet() {
        let input = page(0x01, 48000, 1);
        let mut reader = PageReader::new(input.as_slice());

        assert!(reader.next_page().unwrap().unwrap().continued());
    }

    #[test]
    fn reads_multiple_pages() {
        let mut input = page(0x02, 0, 0);

        input.extend_from_slice(&page(0, 48000, 1));
        input.extend_from_slice(&page(0x04, 96000, 2));

        let mut reader = PageReader::new(input.as_slice());

        for sequence in 0..3 {
            let parsed = reader.next_page().unwrap().unwrap();

            assert_eq!(parsed.sequence(), sequence);
        }

        assert!(reader.next_page().unwrap().is_none());
    }

    #[test]
    fn accepts_empty_input() {
        let mut reader = PageReader::new(b"".as_slice());

        assert!(reader.next_page().unwrap().is_none());
    }

    #[test]
    fn rejects_invalid_capture_pattern() {
        let mut input = page(0, 0, 0);

        input[0] = b'X';

        let mut reader = PageReader::new(input.as_slice());

        assert!(matches!(reader.next_page(), Err(OggError::InvalidCapturePattern)));
    }

    #[test]
    fn rejects_unsupported_version() {
        let mut input = page(0, 0, 0);

        input[4] = 1;

        let mut reader = PageReader::new(input.as_slice());

        assert!(matches!(reader.next_page(), Err(OggError::InvalidVersion)));
    }

    #[test]
    fn rejects_invalid_flags() {
        let input = page(0x80, 0, 0);
        let mut reader = PageReader::new(input.as_slice());

        assert!(matches!(reader.next_page(), Err(OggError::InvalidFlags)));
    }

    #[test]
    fn rejects_truncated_header() {
        let input = page(0, 0, 0);
        let mut reader = PageReader::new(&input[..10]);

        assert!(matches!(
            reader.next_page(),
            Err(OggError::Io(err))
                if err.kind() == io::ErrorKind::UnexpectedEof
        ));
    }

    #[test]
    fn rejects_truncated_body() {
        let mut input = page(0, 0, 0);

        input.pop();

        let mut reader = PageReader::new(input.as_slice());

        assert!(matches!(
            reader.next_page(),
            Err(OggError::Io(err))
                if err.kind() == io::ErrorKind::UnexpectedEof
        ));
    }

    #[test]
    fn rejects_corrupted_page() {
        let mut input = page(0, 0, 0);

        *input.last_mut().unwrap() ^= 1;

        let mut reader = PageReader::new(input.as_slice());

        assert!(matches!(reader.next_page(), Err(OggError::InvalidChecksum)));
    }
}
