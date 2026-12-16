use std::sync::{mpsc::TryRecvError, Arc};

use community_radio::{
    audio::SAMPLE_RATE,
    hub::{AudioPage, BroadcastEvent, BroadcastHub},
    ogg::PageReader,
};

fn page(flags: u8, position: u64, sequence: u32) -> AudioPage {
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

    Arc::new(PageReader::new(bytes.as_slice()).next_page().unwrap().unwrap())
}

#[test]
fn replays_headers_and_audio_in_order() {
    let mut hub = BroadcastHub::default();

    let header = page(0x02, 0, 0);
    let first = page(0, 48000, 1);
    let second = page(0, 96000, 2);

    hub.start(vec![header.clone()]);
    hub.publish_audio(first.clone(), 0);
    hub.publish_audio(second.clone(), 48000);

    let receiver = hub.subscribe(10).unwrap();

    match receiver.try_recv().unwrap() {
        BroadcastEvent::Start { serial, headers } => {
            assert_eq!(serial, 1);
            assert_eq!(headers.len(), 1);
            assert!(Arc::ptr_eq(&headers[0], &header));
        }

        _ => panic!("Expected stream headers"),
    }

    match receiver.try_recv().unwrap() {
        BroadcastEvent::Audio { page, previous_granule } => {
            assert!(Arc::ptr_eq(&page, &first));
            assert_eq!(previous_granule, 0);
        }

        _ => panic!("Expected first audio page"),
    }

    match receiver.try_recv().unwrap() {
        BroadcastEvent::Audio { page, previous_granule } => {
            assert!(Arc::ptr_eq(&page, &second));
            assert_eq!(previous_granule, 48000);
        }

        _ => panic!("Expected second audio page"),
    }

    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn bounds_history_by_page_count() {
    let mut hub = BroadcastHub::default();

    hub.start(vec![page(0x02, 0, 0)]);

    for sequence in 1..=300u32 {
        hub.publish_audio(page(0, sequence as u64, sequence), sequence as u64 - 1);
    }

    let receiver = hub.subscribe(10).unwrap();

    assert!(matches!(receiver.try_recv().unwrap(), BroadcastEvent::Start { .. }));

    let sequences: Vec<_> = receiver
        .try_iter()
        .map(|event| match event {
            BroadcastEvent::Audio { page, .. } => page.sequence(),
            _ => panic!("Unexpected stream start"),
        })
        .collect();

    assert_eq!(sequences.len(), 256);
    assert_eq!(sequences.first(), Some(&45));
    assert_eq!(sequences.last(), Some(&300));
}

#[test]
fn bounds_history_by_audio_duration() {
    let mut hub = BroadcastHub::default();
    let samples = SAMPLE_RATE as u64;

    hub.start(vec![page(0x02, 0, 0)]);

    for sequence in 1..=30u32 {
        hub.publish_audio(
            page(0, sequence as u64 * samples, sequence),
            (sequence as u64 - 1) * samples,
        );
    }

    let receiver = hub.subscribe(10).unwrap();

    assert!(matches!(receiver.try_recv().unwrap(), BroadcastEvent::Start { .. }));

    let sequences: Vec<_> = receiver
        .try_iter()
        .map(|event| match event {
            BroadcastEvent::Audio { page, .. } => page.sequence(),
            _ => panic!("Unexpected stream start"),
        })
        .collect();

    assert_eq!(sequences.len(), 15);
    assert_eq!(sequences.first(), Some(&16));
    assert_eq!(sequences.last(), Some(&30));
}

#[test]
fn distributes_shared_audio_to_independent_subscribers() {
    let mut hub = BroadcastHub::default();

    hub.start(vec![page(0x02, 0, 0)]);

    let first = hub.subscribe(10).unwrap();
    let second = hub.subscribe(10).unwrap();

    assert!(matches!(first.try_recv().unwrap(), BroadcastEvent::Start { .. }));

    assert!(matches!(second.try_recv().unwrap(), BroadcastEvent::Start { .. }));

    let original = page(0, 48000, 1);

    hub.publish_audio(original.clone(), 0);

    for receiver in [&first, &second] {
        match receiver.try_recv().unwrap() {
            BroadcastEvent::Audio { page, previous_granule } => {
                assert!(Arc::ptr_eq(&page, &original));
                assert_eq!(previous_granule, 0);
            }

            _ => panic!("Expected shared audio page"),
        }
    }

    drop(first);

    hub.publish_audio(page(0, 96000, 2), 48000);

    assert_eq!(hub.statistics().subscribers, 1);

    assert!(matches!(second.try_recv().unwrap(), BroadcastEvent::Audio { .. }));
}

#[test]
fn replaces_stream_without_replaying_old_history() {
    let mut hub = BroadcastHub::default();

    hub.start(vec![page(0x02, 0, 0)]);
    hub.publish_audio(page(0, 48000, 1), 0);

    let new_header = page(0x02, 0, 0);
    let new_audio = page(0, 96000, 2);

    hub.start(vec![new_header.clone()]);
    hub.publish_audio(new_audio.clone(), 0);

    let receiver = hub.subscribe(10).unwrap();

    match receiver.try_recv().unwrap() {
        BroadcastEvent::Start { serial, headers } => {
            assert_eq!(serial, 2);
            assert_eq!(headers.len(), 1);
            assert!(Arc::ptr_eq(&headers[0], &new_header));
        }

        _ => panic!("Expected replacement stream"),
    }

    match receiver.try_recv().unwrap() {
        BroadcastEvent::Audio { page, .. } => {
            assert!(Arc::ptr_eq(&page, &new_audio));
        }

        _ => panic!("Expected replacement audio"),
    }

    assert!(matches!(receiver.try_recv(), Err(TryRecvError::Empty)));
}

#[test]
fn async_subscription_replays_history() {
    let mut hub = BroadcastHub::default();

    let header = page(0x02, 0, 0);
    let audio = page(0, 48000, 1);

    hub.start(vec![header.clone()]);
    hub.publish_audio(audio.clone(), 0);

    let receiver = hub.subscribe_async(10).unwrap();

    match receiver.try_recv().unwrap() {
        BroadcastEvent::Start { serial, headers } => {
            assert_eq!(serial, 1);
            assert!(Arc::ptr_eq(&headers[0], &header));
        }

        _ => panic!("Expected stream headers"),
    }

    match receiver.try_recv().unwrap() {
        BroadcastEvent::Audio { page, previous_granule } => {
            assert!(Arc::ptr_eq(&page, &audio));
            assert_eq!(previous_granule, 0);
        }

        _ => panic!("Expected audio page"),
    }

    assert!(receiver.try_recv().is_err());
}

#[test]
fn sync_and_async_subscribers_share_audio() {
    let mut hub = BroadcastHub::default();

    hub.start(vec![page(0x02, 0, 0)]);

    let synchronous = hub.subscribe(10).unwrap();
    let asynchronous = hub.subscribe_async(10).unwrap();

    synchronous.try_recv().unwrap();
    asynchronous.try_recv().unwrap();

    let original = page(0, 48000, 1);

    hub.publish_audio(original.clone(), 0);

    for event in [synchronous.try_recv().unwrap(), asynchronous.try_recv().unwrap()] {
        match event {
            BroadcastEvent::Audio { page, .. } => {
                assert!(Arc::ptr_eq(&page, &original));
            }

            _ => panic!("Expected shared audio page"),
        }
    }

    assert_eq!(hub.statistics().subscribers, 2);
}

#[test]
fn enforces_independent_subscriber_capacity() {
    let mut hub = BroadcastHub::default();

    let _sync_first = hub.subscribe(2).unwrap();
    let _sync_second = hub.subscribe(2).unwrap();

    assert!(hub.subscribe(2).is_err());

    let async_first = hub.subscribe_async(1).unwrap();

    assert!(hub.subscribe_async(1).is_err());

    assert_eq!(hub.sync_subscriber_count(), 2);
    assert_eq!(hub.async_subscriber_count(), 1);
    assert_eq!(hub.subscriber_count(), 3);

    drop(async_first);

    assert_eq!(hub.async_subscriber_count(), 0);

    let _replacement = hub.subscribe_async(1).unwrap();

    let statistics = hub.statistics();

    assert_eq!(statistics.subscribers, 3);
    assert_eq!(statistics.peak_subscribers, 3);
    assert_eq!(statistics.subscriber_rejections, 2);
}

#[test]
fn native_capacity_does_not_restrict_http_subscribers() {
    let mut hub = BroadcastHub::default();

    let _native = hub.subscribe_async(1).unwrap();

    assert!(hub.subscribe_async(1).is_err());

    let _http = hub.subscribe(1).unwrap();

    assert!(hub.subscribe(1).is_err());

    assert_eq!(hub.sync_subscriber_count(), 1);
    assert_eq!(hub.async_subscriber_count(), 1);
    assert_eq!(hub.subscriber_count(), 2);
}

#[test]
fn removes_disconnected_async_subscriber() {
    let mut hub = BroadcastHub::default();

    let receiver = hub.subscribe_async(1).unwrap();

    assert_eq!(hub.statistics().subscribers, 1);

    drop(receiver);

    assert_eq!(hub.statistics().subscribers, 0);

    let _replacement = hub.subscribe_async(1).unwrap();

    assert_eq!(hub.statistics().subscribers, 1);
}

#[test]
fn drops_slow_async_subscriber_without_blocking_others() {
    let mut hub = BroadcastHub::default();

    hub.start(vec![page(0x02, 0, 0)]);

    let slow = hub.subscribe_async(10).unwrap();
    let fast = hub.subscribe(10).unwrap();

    fast.try_recv().unwrap();

    for sequence in 1..=400u32 {
        hub.publish_audio(page(0, sequence as u64, sequence), sequence as u64 - 1);

        assert!(fast.try_recv().is_ok());
    }

    let statistics = hub.statistics();

    assert_eq!(statistics.subscribers, 1);
    assert_eq!(statistics.slow_subscriber_drops, 1);
    assert!(slow.is_closed());
}

#[test]
fn async_subscriber_receives_live_audio() {
    let mut hub = BroadcastHub::default();

    let receiver = hub.subscribe_async(1).unwrap();

    hub.start(vec![page(0x02, 0, 0)]);
    hub.publish_audio(page(0, 48000, 1), 0);

    smol::block_on(async {
        assert!(matches!(receiver.recv().await.unwrap(), BroadcastEvent::Start { .. }));

        assert!(matches!(receiver.recv().await.unwrap(), BroadcastEvent::Audio { .. }));
    });
}
