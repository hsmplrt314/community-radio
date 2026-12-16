use std::time::Duration;

use community_radio::{
    irc::read_frame,
    transport::{Connection, TransportError},
};

use smol::{
    future,
    io::{AsyncWriteExt, BufReader},
    net::TcpListener,
    Timer,
};

#[test]
fn registers_and_joins_channel() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();

                let mut reader = BufReader::new(writer.clone());

                assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), "CAP LS 302");

                writer.write_all(b"CAP * LS :no-history no-autojoin\r\n").await.unwrap();

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "CAP REQ :no-autojoin no-history"
                );

                writer.write_all(b"CAP * ACK :no-autojoin no-history\r\n").await.unwrap();

                assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), "NICK radiobot");

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "USER community-radio 0 * :Community Radio"
                );

                assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), "CAP END");

                writer.write_all(b"PING :registration-test\r\n").await.unwrap();

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "PONG :registration-test"
                );

                writer.write_all(b":irc.dark.fi 001 radiobot :Welcome\r\n").await.unwrap();

                assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), "JOIN #music");

                writer.write_all(b":radiobot!user@host JOIN :#music\r\n").await.unwrap();
            });

            let mut connection = Connection::connect(&address.to_string()).await.unwrap();

            connection.register("radiobot", "community-radio").await.unwrap();

            connection.join("#music").await.unwrap();

            assert_eq!(connection.receive().await.unwrap(), ":radiobot!user@host JOIN :#music");

            server.await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Transport integration test timed out");
        },
    ));
}

#[test]
fn rejects_missing_capability() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();

                let mut reader = BufReader::new(writer.clone());

                assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), "CAP LS 302");

                writer.write_all(b"CAP * LS :no-history\r\n").await.unwrap();
            });

            let mut connection = Connection::connect(&address.to_string()).await.unwrap();

            let result = connection.register("radiobot", "community-radio").await;

            assert!(matches!(result, Err(TransportError::MissingCapability)));

            server.await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Capability integration test timed out");
        },
    ));
}

#[test]
fn detects_disconnection() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (stream, _) = listener.accept().await.unwrap();

                drop(stream);
            });

            let mut connection = Connection::connect(&address.to_string()).await.unwrap();

            server.await;

            assert!(matches!(connection.receive().await, Err(TransportError::Disconnected)));
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Disconnection integration test timed out");
        },
    ));
}
