#![cfg(feature = "p2p")]

use std::{
    fs,
    net::TcpListener,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use community_radio::{
    hub::{BroadcastEvent, BroadcastHub},
    ogg::PageReader,
    p2p::{
        client::RadioClient,
        decoder::FrameDecoder,
        encoder::FrameEncoder,
        local_settings,
        message::{
            RadioPing, RadioPong, RadioStreamFrame, RadioSubscription, RadioSubscriptionStatus,
            REASON_ALREADY_SUBSCRIBED, REASON_INVALID_NONCE, REASON_NONE, SUBSCRIPTION_ACCEPTED,
            SUBSCRIPTION_REJECTED, SUBSCRIPTION_RELEASED, SUBSCRIPTION_START, SUBSCRIPTION_STOP,
        },
        register_protocol, register_station_protocol,
        station::RadioStation,
    },
};

use darkfi::net::{ChannelPtr, MessageSubscription, P2p, P2pPtr};

use smol::{future, Executor, Timer};
use url::Url;

type TestResult<T> = Result<T, Box<dyn std::error::Error + Send + Sync>>;

async fn wait_for_channel(p2p: &P2pPtr) -> TestResult<ChannelPtr> {
    for _ in 0..200 {
        if let Some(channel) =
            p2p.hosts().channels().into_iter().find(|channel| !channel.is_stopped())
        {
            return Ok(channel)
        }

        Timer::after(Duration::from_millis(50)).await;
    }

    Err("Timed out waiting for native radio connection".into())
}

async fn exchange(listener: &P2pPtr) -> TestResult<()> {
    let channel = wait_for_channel(listener).await?;

    println!("PASS: Native DarkFi connection established");

    let pong_sub = channel.subscribe_msg::<RadioPong>().await?;

    let result: TestResult<()> = async {
        for nonce in [42, 1337, u64::MAX] {
            channel.send(&RadioPing { nonce }).await?;

            println!("Sent RadioPing: {nonce}");

            let pong = pong_sub.receive_with_timeout(5).await?;

            if pong.nonce != nonce {
                return Err(
                    format!("Nonce mismatch: expected {nonce}, received {}", pong.nonce).into()
                )
            }

            println!("PASS: Received RadioPong: {}", pong.nonce);
        }

        Ok(())
    }
    .await;

    pong_sub.unsubscribe().await;

    result
}

async fn exchange_audio(station: &P2pPtr, listener: &P2pPtr, directory: &Path) -> TestResult<()> {
    let source = fs::read(directory.join("source.ogg"))?;

    let mut reader = PageReader::new(source.as_slice());

    let mut headers = Vec::new();
    let mut header_packets = 0usize;

    while header_packets < 3 {
        let page = reader.next_page()?.ok_or("Missing Vorbis headers")?;

        header_packets += page.segments().iter().filter(|&&segment| segment < 255).count();

        if header_packets > 3 || headers.len() >= 16 {
            return Err("Unsupported Vorbis header layout".into())
        }

        headers.push(Arc::new(page));
    }

    let mut hub = BroadcastHub::default();
    let receiver = hub.subscribe(1)?;

    hub.start(headers);

    let station_channel = wait_for_channel(station).await?;
    let listener_channel = wait_for_channel(listener).await?;

    let subscription = listener_channel.subscribe_msg::<RadioStreamFrame>().await?;

    let result: TestResult<()> = async {
        let mut encoder = FrameEncoder::default();
        let mut decoder = FrameDecoder::default();

        let mut output = Vec::new();
        let mut original = Vec::new();

        let mut frames_sent = 0usize;
        let mut frames_received = 0usize;
        let mut audio_pages = 0usize;
        let mut previous_granule = 0u64;
        let mut ended = false;

        println!("PASS: Native audio channels established");

        loop {
            let event = receiver.try_recv()?;

            for frame in encoder.encode(&event)? {
                original.extend_from_slice(frame.payload.bytes());

                station_channel.send(&frame).await?;

                frames_sent += 1;

                let received = subscription.receive_with_timeout(5).await?;

                frames_received += 1;

                if received.as_ref() != &frame {
                    return Err("Audio frame changed in transit".into())
                }

                if let Some(page) = decoder.decode(&received)? {
                    output.extend_from_slice(page.bytes());
                }
            }

            if let BroadcastEvent::Audio { page, .. } = event {
                audio_pages += 1;

                if page.end() {
                    ended = true;
                    break
                }
            }

            let Some(page) = reader.next_page()? else { break };

            let previous = previous_granule;

            if let Some(position) = page.granule_position() {
                previous_granule = position;
            }

            hub.publish_audio(Arc::new(page), previous);
        }

        if !ended || audio_pages == 0 {
            return Err("Incomplete audio transmission".into())
        }

        if reader.next_page()?.is_some() {
            return Err("Unexpected trailing Ogg pages".into())
        }

        hub.finish();

        if original != source {
            return Err("Original audio pages were not preserved".into())
        }

        if frames_sent != frames_received {
            return Err("Audio frame count mismatch".into())
        }

        fs::write(directory.join("received.ogg"), &output)?;

        println!("PASS: Original encoded audio preserved");
        println!("PASS: Frames sent: {frames_sent}");
        println!("PASS: Frames received: {frames_received}");
        println!("PASS: Audio pages: {audio_pages}");
        println!("PASS: Source bytes: {}", source.len());
        println!("PASS: Reconstructed bytes: {}", output.len());
        println!("PASS: Received Ogg file written");

        Ok(())
    }
    .await;

    subscription.unsubscribe().await;

    result
}

async fn wait_for_subscribers(station: &RadioStation, expected: usize) -> TestResult<()> {
    for _ in 0..100 {
        if station.subscriber_count() == expected {
            return Ok(())
        }

        Timer::after(Duration::from_millis(20)).await;
    }

    Err(format!("Expected {expected} subscribers, found {}", station.subscriber_count()).into())
}

async fn subscription_control(
    channel: &ChannelPtr,
    statuses: &MessageSubscription<RadioSubscriptionStatus>,
    nonce: u64,
    action: u8,
    expected_status: u8,
    expected_reason: u8,
) -> TestResult<()> {
    channel.send(&RadioSubscription { nonce, action }).await?;

    let response = statuses.receive_with_timeout(5).await?;

    assert_eq!(response.nonce, nonce);
    assert_eq!(response.status, expected_status);
    assert_eq!(response.reason, expected_reason);

    Ok(())
}

async fn exchange_subscription(
    listener: &P2pPtr,
    radio: &RadioStation,
    hub: &Arc<Mutex<BroadcastHub>>,
    directory: &Path,
) -> TestResult<()> {
    let source = fs::read(directory.join("source.ogg"))?;
    let mut reader = PageReader::new(source.as_slice());

    let mut headers = Vec::new();
    let mut packets = 0usize;

    while packets < 3 {
        let page = reader.next_page()?.ok_or("Missing Vorbis headers")?;

        packets += page.segments().iter().filter(|&&segment| segment < 255).count();

        if packets > 3 || headers.len() >= 16 {
            return Err("Invalid Vorbis header layout".into())
        }

        headers.push(Arc::new(page));
    }

    let header_count = headers.len();

    hub.lock().unwrap().start(headers);

    let channel = wait_for_channel(listener).await?;

    let subscription = channel.subscribe_msg::<RadioStreamFrame>().await?;

    let statuses = channel.subscribe_msg::<RadioSubscriptionStatus>().await?;

    let result: TestResult<()> = async {
        assert_eq!(radio.subscriber_count(), 0);

        subscription_control(
            &channel,
            &statuses,
            100,
            SUBSCRIPTION_START,
            SUBSCRIPTION_ACCEPTED,
            REASON_NONE,
        )
        .await?;

        wait_for_subscribers(radio, 1).await?;

        println!("PASS: Native subscription accepted");

        subscription_control(
            &channel,
            &statuses,
            101,
            SUBSCRIPTION_START,
            SUBSCRIPTION_REJECTED,
            REASON_ALREADY_SUBSCRIBED,
        )
        .await?;

        assert_eq!(radio.subscriber_count(), 1);

        println!("PASS: Duplicate subscription rejected");

        subscription_control(
            &channel,
            &statuses,
            999,
            SUBSCRIPTION_STOP,
            SUBSCRIPTION_REJECTED,
            REASON_INVALID_NONCE,
        )
        .await?;

        assert_eq!(radio.subscriber_count(), 1);

        println!("PASS: Incorrect unsubscribe nonce rejected");

        let mut decoder = FrameDecoder::default();
        let mut output = Vec::new();

        for _ in 0..header_count {
            let frame = subscription.receive_with_timeout(5).await?;

            if let Some(page) = decoder.decode(&frame)? {
                output.extend_from_slice(page.bytes());
            }
        }

        println!("PASS: Stream headers received automatically");

        let mut previous_granule = 0u64;
        let mut audio_pages = 0usize;
        let mut ended = false;

        while let Some(page) = reader.next_page()? {
            let previous = previous_granule;

            if let Some(position) = page.granule_position() {
                previous_granule = position;
            }

            ended = page.end();

            hub.lock().unwrap().publish_audio(Arc::new(page), previous);

            let frame = subscription.receive_with_timeout(5).await?;

            if let Some(page) = decoder.decode(&frame)? {
                output.extend_from_slice(page.bytes());
            }

            audio_pages += 1;

            Timer::after(Duration::from_millis(100)).await;

            if ended {
                break
            }
        }

        if !ended || audio_pages == 0 {
            return Err("Incomplete subscription audio".into())
        }

        fs::write(directory.join("subscribed.ogg"), &output)?;

        println!("PASS: Audio delivered by station protocol");
        println!("PASS: Audio pages received: {audio_pages}");

        subscription_control(
            &channel,
            &statuses,
            100,
            SUBSCRIPTION_STOP,
            SUBSCRIPTION_RELEASED,
            REASON_NONE,
        )
        .await?;

        wait_for_subscribers(radio, 0).await?;

        println!("PASS: Unsubscribe acknowledged");

        hub.lock().unwrap().finish();

        subscription_control(
            &channel,
            &statuses,
            100,
            SUBSCRIPTION_STOP,
            SUBSCRIPTION_REJECTED,
            REASON_INVALID_NONCE,
        )
        .await?;

        println!("PASS: Stale unsubscribe rejected");

        subscription_control(
            &channel,
            &statuses,
            102,
            SUBSCRIPTION_START,
            SUBSCRIPTION_ACCEPTED,
            REASON_NONE,
        )
        .await?;

        wait_for_subscribers(radio, 1).await?;

        println!("PASS: Native resubscription accepted");

        subscription_control(
            &channel,
            &statuses,
            102,
            SUBSCRIPTION_STOP,
            SUBSCRIPTION_RELEASED,
            REASON_NONE,
        )
        .await?;

        wait_for_subscribers(radio, 0).await?;

        println!("PASS: Second subscription released");

        Ok(())
    }
    .await;

    subscription.unsubscribe().await;
    statuses.unsubscribe().await;

    result
}

async fn exchange_client(
    listener: &P2pPtr,
    radio: &RadioStation,
    hub: &Arc<Mutex<BroadcastHub>>,
    directory: &Path,
) -> TestResult<()> {
    let source = fs::read(directory.join("source.ogg"))?;
    let mut reader = PageReader::new(source.as_slice());

    let mut headers = Vec::new();
    let mut packets = 0usize;

    while packets < 3 {
        let page = reader.next_page()?.ok_or("Missing Vorbis headers")?;

        packets += page.segments().iter().filter(|&&segment| segment < 255).count();

        if packets > 3 || headers.len() >= 16 {
            return Err("Invalid Vorbis header layout".into())
        }

        headers.push(Arc::new(page));
    }

    hub.lock().unwrap().start(headers.clone());

    let channel = wait_for_channel(listener).await?;

    let mut client = RadioClient::subscribe(channel, 300).await?;

    wait_for_subscribers(radio, 1).await?;

    println!("PASS: Hardened client subscribed");

    let mut output = Vec::new();

    for _ in 0..headers.len() {
        let page = client.next_page().await?;

        output.extend_from_slice(page.bytes());
    }

    let mut previous_granule = 0u64;
    let mut ended = false;

    while let Some(page) = reader.next_page()? {
        let previous = previous_granule;

        if let Some(position) = page.granule_position() {
            previous_granule = position;
        }

        ended = page.end();

        hub.lock().unwrap().publish_audio(Arc::new(page), previous);

        let received = client.next_page().await?;

        output.extend_from_slice(received.bytes());

        if ended {
            break
        }
    }

    assert!(ended);

    fs::write(directory.join("client.ogg"), output)?;

    println!("PASS: Hardened client reconstructed audio");

    client.unsubscribe().await?;

    wait_for_subscribers(radio, 0).await?;

    hub.lock().unwrap().finish();

    println!("PASS: Hardened client released subscription");

    Ok(())
}

async fn exchange_overflow(
    station: &P2pPtr,
    listener: &P2pPtr,
    radio: &RadioStation,
) -> TestResult<()> {
    let station_channel = wait_for_channel(station).await?;
    let listener_channel = wait_for_channel(listener).await?;

    let client = RadioClient::subscribe(listener_channel.clone(), 400).await?;

    wait_for_subscribers(radio, 1).await?;

    println!("PASS: Overflow test subscription accepted");

    let source = std::env::var_os("RADIO_P2P_FIXTURE").ok_or("Missing RADIO_P2P_FIXTURE")?;

    let source = fs::read(Path::new(&source).join("source.ogg"))?;

    let mut reader = PageReader::new(source.as_slice());

    let page = reader.next_page()?.ok_or("Missing Ogg page")?;

    let mut encoder = FrameEncoder::default();

    let frames =
        encoder.encode(&BroadcastEvent::Start { serial: 1, headers: vec![Arc::new(page)] })?;

    let frame = frames.first().ok_or("Missing encoded frame")?;

    let mut sent = 0usize;

    for _ in 0..600 {
        if station_channel.is_stopped() {
            break
        }

        if station_channel.send(frame).await.is_err() {
            break
        }

        sent += 1;
    }

    println!("Overflow test frames sent: {sent}");

    for _ in 0..250 {
        if listener_channel.is_stopped() {
            break
        }

        Timer::after(Duration::from_millis(20)).await;
    }

    assert!(listener_channel.is_stopped(), "Overflow did not close listener connection");

    wait_for_subscribers(radio, 0).await?;

    drop(client);

    println!("PASS: Saturated audio receiver disconnected");
    println!("PASS: Station subscription capacity recovered");

    Ok(())
}

async fn exchange_disconnect(listener: &P2pPtr, radio: &RadioStation) -> TestResult<()> {
    let channel = wait_for_channel(listener).await?;

    let statuses = channel.subscribe_msg::<RadioSubscriptionStatus>().await?;

    subscription_control(
        &channel,
        &statuses,
        200,
        SUBSCRIPTION_START,
        SUBSCRIPTION_ACCEPTED,
        REASON_NONE,
    )
    .await?;

    wait_for_subscribers(radio, 1).await?;

    println!("PASS: Disconnect test subscription accepted");

    statuses.unsubscribe().await;

    // Close the connection without sending SUBSCRIPTION_STOP.
    channel.stop().await;

    wait_for_subscribers(radio, 0).await?;

    println!("PASS: Disconnected peer subscription released");
    println!("PASS: No explicit unsubscribe required");

    Ok(())
}

async fn run_exchange(
    executor: Arc<Executor<'static>>,
    client_only: bool,
    overflow_only: bool,
) -> TestResult<()> {
    let socket = TcpListener::bind("127.0.0.1:0")?;
    let address = socket.local_addr()?;
    drop(socket);

    let station_url = Url::parse(&format!("tcp://{address}"))?;

    let mut station_settings = local_settings();

    station_settings.inbound_addrs = vec![station_url.clone()];

    let station = P2p::new(station_settings, executor.clone()).await?;

    let hub = Arc::new(Mutex::new(BroadcastHub::default()));

    let radio = RadioStation::new(hub.clone(), 8);

    register_station_protocol(&station, Some(radio.clone())).await;

    let mut listener_settings = local_settings();

    listener_settings.peers = vec![station_url];
    listener_settings.inbound_connections = 0;

    let listener = P2p::new(listener_settings, executor).await?;

    register_protocol(&listener).await;

    let result: TestResult<()> = async {
        station.clone().start().await?;

        println!("PASS: Station node started at {address}");

        listener.clone().start().await?;

        println!("PASS: Listener node started");

        exchange(&listener).await?;

        if let Some(directory) = std::env::var_os("RADIO_P2P_FIXTURE") {
            let directory = Path::new(&directory);

            if overflow_only {
                exchange_overflow(&station, &listener, &radio).await?;
            } else if client_only {
                exchange_client(&listener, &radio, &hub, directory).await?;
            } else {
                exchange_audio(&station, &listener, directory).await?;

                exchange_subscription(&listener, &radio, &hub, directory).await?;

                exchange_disconnect(&listener, &radio).await?;
            }
        } else if client_only || overflow_only {
            return Err("Missing RADIO_P2P_FIXTURE".into())
        }

        Ok(())
    }
    .await;

    listener.stop().await;
    station.stop().await;

    println!("PASS: Both native radio nodes stopped");

    result
}

#[test]
fn native_radio_ping_pong() {
    let executor = Arc::new(Executor::new());

    let result = future::block_on(executor.run(future::race(
        run_exchange(executor.clone(), false, false),
        async {
            Timer::after(Duration::from_secs(45)).await;

            Err("Native radio integration test timed out".into())
        },
    )));

    result.expect("Native radio protocol exchange failed");
}

#[test]
#[ignore = "requires RADIO_P2P_FIXTURE"]
fn native_radio_hardened_client() {
    let executor = Arc::new(Executor::new());

    let result = future::block_on(executor.run(future::race(
        run_exchange(executor.clone(), true, false),
        async {
            Timer::after(Duration::from_secs(45)).await;

            Err("Native radio client integration test timed out".into())
        },
    )));

    result.expect("Native radio client exchange failed");
}

#[test]
#[ignore = "requires RADIO_P2P_FIXTURE"]
fn native_radio_audio_overflow() {
    let executor = Arc::new(Executor::new());

    let result = future::block_on(executor.run(future::race(
        run_exchange(executor.clone(), false, true),
        async {
            Timer::after(Duration::from_secs(45)).await;

            Err("Native radio overflow test timed out".into())
        },
    )));

    result.expect("Native radio overflow test failed");
}
