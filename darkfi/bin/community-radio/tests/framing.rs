use std::time::Duration;

use community_radio::irc::{FrameReader, ProtocolError, MAX_INCOMING_LINE_LEN};
use smol::{
    future,
    io::{AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    Timer,
};

#[test]
fn preserves_partial_frame_after_cancellation() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();

            let stream = TcpStream::connect(address).await.unwrap();
            let (mut writer, _) = listener.accept().await.unwrap();

            let mut reader = FrameReader::new(BufReader::new(stream));

            writer.write_all(b":alice PRIVMSG ").await.unwrap();

            let completed = future::race(
                async {
                    reader.read_frame().await.unwrap();
                    true
                },
                async {
                    Timer::after(Duration::from_millis(100)).await;
                    false
                },
            )
            .await;

            assert!(!completed);

            writer.write_all(b"#music :hello\r\n").await.unwrap();

            assert_eq!(
                reader.read_frame().await.unwrap(),
                Some(":alice PRIVMSG #music :hello".into())
            );
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Frame cancellation test timed out");
        },
    ));
}

#[test]
fn reads_multiple_buffered_frames() {
    smol::block_on(async {
        let input = &b"PING one\r\nPING two\n"[..];
        let mut reader = FrameReader::new(BufReader::new(input));

        assert_eq!(reader.read_frame().await.unwrap(), Some("PING one".into()));
        assert_eq!(reader.read_frame().await.unwrap(), Some("PING two".into()));
        assert_eq!(reader.read_frame().await.unwrap(), None);
    });
}

#[test]
fn rejects_incomplete_buffered_frame() {
    smol::block_on(async {
        let input = &b"PING unfinished"[..];
        let mut reader = FrameReader::new(BufReader::new(input));

        assert!(matches!(reader.read_frame().await, Err(ProtocolError::IncompleteFrame)));
    });
}

#[test]
fn rejects_oversized_buffered_frame() {
    smol::block_on(async {
        let mut input = vec![b'a'; MAX_INCOMING_LINE_LEN];
        input.push(b'\n');

        let mut reader = FrameReader::new(BufReader::new(input.as_slice()));

        assert!(matches!(reader.read_frame().await, Err(ProtocolError::LineTooLong)));
    });
}

#[test]
fn rejects_invalid_utf8_in_buffered_frame() {
    smol::block_on(async {
        let input = &b"PING \xff\r\n"[..];
        let mut reader = FrameReader::new(BufReader::new(input));

        assert!(matches!(reader.read_frame().await, Err(ProtocolError::InvalidUtf8)));
    });
}
