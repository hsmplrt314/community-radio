use community_radio::{
    ogg::{Page, PageReader},
    stream::{ListenerStream, StreamError},
};

fn page(flags: u8, position: u64, sequence: u32) -> Page {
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
            if crc & 0x80000000 != 0 {
                crc = (crc << 1) ^ 0x04c11db7;
            } else {
                crc <<= 1;
            }
        }
    }

    bytes[22..26].copy_from_slice(&crc.to_le_bytes());

    PageReader::new(bytes.as_slice()).next_page().unwrap().unwrap()
}

#[test]
fn rewrites_stream_serial() {
    let original = page(0x02, 0, 0);
    let rewritten = original.rewrite(100, 0, Some(0));

    assert_eq!(rewritten.serial(), 100);
    assert_eq!(original.serial(), 42);
}

#[test]
fn rewrites_page_sequence() {
    let original = page(0, 48000, 42);
    let rewritten = original.rewrite(100, 2, Some(48000));

    assert_eq!(rewritten.sequence(), 2);
}

#[test]
fn rewrites_granule_position() {
    let original = page(0, 96000, 42);
    let rewritten = original.rewrite(100, 2, Some(48000));

    assert_eq!(rewritten.granule_position(), Some(48000));
}

#[test]
fn preserves_unknown_granule_position() {
    let original = page(0, u64::MAX, 42);
    let rewritten = original.rewrite(100, 2, None);

    assert_eq!(rewritten.granule_position(), None);
}

#[test]
fn preserves_page_body() {
    let original = page(0, 48000, 42);
    let rewritten = original.rewrite(100, 2, Some(0));

    assert_eq!(original.body(), rewritten.body());
    assert_eq!(original.segments(), rewritten.segments());
}

#[test]
fn recalculates_valid_checksum() {
    let original = page(0, 48000, 42);
    let rewritten = original.rewrite(100, 2, Some(0));

    let parsed = PageReader::new(rewritten.bytes()).next_page().unwrap().unwrap();

    assert_eq!(parsed, rewritten);
}

#[test]
fn initializes_listener_headers() {
    let mut stream = ListenerStream::new(100, 42);

    let first = stream.header(&page(0x02, 0, 0)).unwrap();
    let second = stream.header(&page(0, 0, 1)).unwrap();

    assert_eq!(first.sequence(), 0);
    assert_eq!(second.sequence(), 1);
    assert_eq!(first.serial(), 100);
    assert_eq!(second.serial(), 100);
}

#[test]
fn rebases_late_listener_position() {
    let mut stream = ListenerStream::new(100, 42);

    stream.header(&page(0x02, 0, 0)).unwrap();
    stream.header(&page(0, 0, 1)).unwrap();

    let audio = stream.audio(&page(0, 8160000, 170), 8112000).unwrap().unwrap();

    assert_eq!(audio.sequence(), 2);
    assert_eq!(audio.granule_position(), Some(48000));
}

#[test]
fn preserves_relative_audio_timing() {
    let mut stream = ListenerStream::new(100, 42);

    stream.audio(&page(0, 8160000, 170), 8112000).unwrap();

    let audio = stream.audio(&page(0, 8208000, 171), 8160000).unwrap().unwrap();

    assert_eq!(audio.granule_position(), Some(96000));
}

#[test]
fn waits_for_complete_packet_boundary() {
    let mut stream = ListenerStream::new(100, 42);

    assert!(stream.audio(&page(0x01, 48000, 10), 0).unwrap().is_none());

    let audio = stream.audio(&page(0, 96000, 11), 48000).unwrap().unwrap();

    assert_eq!(audio.granule_position(), Some(48000));
}

#[test]
fn waits_for_known_granule_position() {
    let mut stream = ListenerStream::new(100, 42);

    assert!(stream.audio(&page(0, u64::MAX, 10), 0).unwrap().is_none());
}

#[test]
fn rejects_backward_granule_position() {
    let mut stream = ListenerStream::new(100, 42);

    stream.audio(&page(0, 96000, 10), 48000).unwrap();

    assert_eq!(stream.audio(&page(0, 72000, 11), 96000), Err(StreamError::InvalidPosition));
}

#[test]
fn rejects_unexpected_stream_serial() {
    let mut stream = ListenerStream::new(100, 42);

    let audio = page(0, 48000, 10).rewrite(99, 10, Some(48000));

    assert_eq!(stream.audio(&audio, 0), Err(StreamError::InvalidSerial));
}

#[test]
fn preserves_end_of_stream_flag() {
    let mut stream = ListenerStream::new(100, 42);

    let audio = stream.audio(&page(0x04, 48000, 10), 0).unwrap().unwrap();

    assert!(audio.end());
}

#[test]
fn maintains_independent_listener_timelines() {
    let mut first = ListenerStream::new(100, 42);
    let mut second = ListenerStream::new(101, 42);

    first.audio(&page(0, 48000, 2), 0).unwrap();

    let original = page(0, 96000, 3);

    let a = first.audio(&original, 48000).unwrap().unwrap();
    let b = second.audio(&original, 48000).unwrap().unwrap();

    assert_eq!(a.granule_position(), Some(96000));
    assert_eq!(b.granule_position(), Some(48000));

    assert_ne!(a.serial(), b.serial());
}
