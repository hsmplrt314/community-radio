use std::time::Duration;

use community_radio::{
    irc::read_frame,
    session::{IncomingMessage, Session},
    transport::TransportError,
};

use smol::{
    future,
    io::{AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    Timer,
};

async fn register_client(reader: &mut BufReader<TcpStream>, writer: &mut TcpStream) {
    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "CAP LS 302");

    writer.write_all(b"CAP * LS :no-history no-autojoin\r\n").await.unwrap();

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "CAP REQ :no-autojoin no-history");

    writer.write_all(b"CAP * ACK :no-autojoin no-history\r\n").await.unwrap();

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "NICK radiobot");

    assert_eq!(
        read_frame(reader).await.unwrap().unwrap(),
        "USER community-radio 0 * :Community Radio"
    );

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "CAP END");

    writer.write_all(b":irc.dark.fi 001 radiobot :Welcome\r\n").await.unwrap();

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "JOIN #music");
}

#[test]
fn receives_channel_messages_and_sends_reply() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();

                let mut reader = BufReader::new(writer.clone());

                register_client(&mut reader, &mut writer).await;

                writer
                    .write_all(
                        b":radiobot!user@host JOIN :#music\r\n\
                        :alice PRIVMSG #general :ignore this\r\n\
                        :radiobot PRIVMSG #music :own message\r\n\
                        PING :session-test\r\n",
                    )
                    .await
                    .unwrap();

                assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), "PONG :session-test");

                writer.write_all(b":alice PRIVMSG #music :hello radio\r\n").await.unwrap();

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "PRIVMSG #music :hello alice"
                );
            });

            let mut session =
                Session::connect(&address.to_string(), "radiobot", "community-radio", "#music")
                    .await
                    .unwrap();

            assert_eq!(session.nickname(), "radiobot");
            assert_eq!(session.channel(), "#music");

            assert_eq!(
                session.next_message().await.unwrap(),
                IncomingMessage {
                    nickname: "alice".into(),
                    channel: "#music".into(),
                    body: "hello radio".into(),
                }
            );

            session.send_message("hello alice").await.unwrap();

            server.await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Session integration test timed out");
        },
    ));
}

#[test]
fn detects_rejected_channel_join() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();

                let mut reader = BufReader::new(writer.clone());

                register_client(&mut reader, &mut writer).await;

                writer
                    .write_all(b":irc.dark.fi 403 radiobot #music :No such channel\r\n")
                    .await
                    .unwrap();
            });

            let result =
                Session::connect(&address.to_string(), "radiobot", "community-radio", "#music")
                    .await;

            assert!(matches!(
                result,
                Err(TransportError::JoinRejected(code))
                if code == "403"
            ));

            server.await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Join rejection test timed out");
        },
    ));
}

#[test]
fn detects_channel_departure() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();

            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();

                let mut reader = BufReader::new(writer.clone());

                register_client(&mut reader, &mut writer).await;

                writer
                    .write_all(
                        b":radiobot JOIN :#music\r\n\
                    :radiobot PART #music :Bye\r\n",
                    )
                    .await
                    .unwrap();
            });

            let mut session =
                Session::connect(&address.to_string(), "radiobot", "community-radio", "#music")
                    .await
                    .unwrap();

            assert!(matches!(session.next_message().await, Err(TransportError::ChannelLeft)));

            server.await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Channel departure test timed out");
        },
    ));
}

#[test]
fn maintains_connection_with_heartbeat() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(writer.clone());

                register_client(&mut reader, &mut writer).await;

                writer.write_all(b":radiobot JOIN :#music\r\n").await.unwrap();

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "PING radio-heartbeat-1"
                );

                writer.write_all(b":irc.dark.fi PONG :radio-heartbeat-1\r\n").await.unwrap();

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "PING radio-heartbeat-2"
                );

                writer
                    .write_all(
                        b":irc.dark.fi PONG :radio-heartbeat-2\r\n\
                    :alice PRIVMSG #music :hello radio\r\n",
                    )
                    .await
                    .unwrap();
            });

            let mut session =
                Session::connect(&address.to_string(), "radiobot", "community-radio", "#music")
                    .await
                    .unwrap();

            session.set_heartbeat(Duration::from_millis(100), Duration::from_secs(1));

            assert_eq!(
                session.next_message().await.unwrap(),
                IncomingMessage {
                    nickname: "alice".into(),
                    channel: "#music".into(),
                    body: "hello radio".into(),
                }
            );

            server.await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Heartbeat integration test timed out");
        },
    ));
}

#[test]
fn detects_unresponsive_connection() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(writer.clone());

                register_client(&mut reader, &mut writer).await;

                writer.write_all(b":radiobot JOIN :#music\r\n").await.unwrap();

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "PING radio-heartbeat-1"
                );

                writer.write_all(b":irc.dark.fi PONG :wrong-token\r\n").await.unwrap();

                Timer::after(Duration::from_secs(2)).await;
            });

            let mut session =
                Session::connect(&address.to_string(), "radiobot", "community-radio", "#music")
                    .await
                    .unwrap();

            session.set_heartbeat(Duration::from_millis(100), Duration::from_millis(300));

            assert!(matches!(
                session.next_message().await,
                Err(TransportError::Timeout("heartbeat"))
            ));

            server.cancel().await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Heartbeat timeout test timed out");
        },
    ));
}

#[test]
fn periodic_polling_preserves_heartbeat_and_messages() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                let (mut writer, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(writer.clone());

                register_client(&mut reader, &mut writer).await;

                writer.write_all(b":radiobot JOIN :#music\r\n").await.unwrap();

                assert_eq!(
                    read_frame(&mut reader).await.unwrap().unwrap(),
                    "PING radio-heartbeat-1"
                );

                writer
                    .write_all(
                        b":irc.dark.fi PONG :radio-heartbeat-1\r\n\
                          :alice PRIVMSG #music :!now\r\n",
                    )
                    .await
                    .unwrap();
            });

            let mut session =
                Session::connect(&address.to_string(), "radiobot", "community-radio", "#music")
                    .await
                    .unwrap();

            session.set_heartbeat(Duration::from_millis(200), Duration::from_secs(1));

            let mut idle_polls = 0;

            loop {
                match session.poll_message(Duration::from_millis(25)).await.unwrap() {
                    Some(message) => {
                        assert_eq!(message.nickname, "alice");
                        assert_eq!(message.channel, "#music");
                        assert_eq!(message.body, "!now");
                        break
                    }

                    None => idle_polls += 1,
                }
            }

            assert!(idle_polls > 0);

            server.await;
        },
        async {
            Timer::after(Duration::from_secs(5)).await;
            panic!("Periodic session polling test timed out");
        },
    ));
}
