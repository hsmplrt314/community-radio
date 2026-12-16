use std::time::Duration;

use community_radio::{irc::read_frame, session::IncomingMessage, supervisor::Supervisor};
use smol::{
    channel, future,
    io::{AsyncWriteExt, BufReader},
    net::{TcpListener, TcpStream},
    Timer,
};

async fn register_client(reader: &mut BufReader<TcpStream>, writer: &mut TcpStream) {
    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "CAP LS 302");

    writer.write_all(b":irc.dark.fi CAP * LS :no-history no-autojoin\r\n").await.unwrap();

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "CAP REQ :no-autojoin no-history");

    writer.write_all(b":irc.dark.fi CAP * ACK :no-autojoin no-history\r\n").await.unwrap();

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "NICK radiobot");

    assert_eq!(
        read_frame(reader).await.unwrap().unwrap(),
        "USER community-radio 0 * :Community Radio"
    );

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "CAP END");

    writer.write_all(b":irc.dark.fi 001 radiobot :Welcome\r\n").await.unwrap();

    assert_eq!(read_frame(reader).await.unwrap().unwrap(), "JOIN #music");

    writer.write_all(b":radiobot!~anon@darkirc JOIN :#music\r\n").await.unwrap();
}

#[test]
fn reconnects_after_disconnection() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                for body in ["before disconnect", "after reconnect"] {
                    let (mut writer, _) = listener.accept().await.unwrap();
                    let mut reader = BufReader::new(writer.clone());

                    register_client(&mut reader, &mut writer).await;

                    let message = format!(":alice!~anon@darkirc PRIVMSG #music :{body}\r\n");

                    writer.write_all(message.as_bytes()).await.unwrap();
                }
            });

            let supervisor = Supervisor::new(
                address.to_string(),
                "radiobot".into(),
                "community-radio".into(),
                "#music".into(),
            );

            let (sender, receiver) = channel::bounded(4);

            let client = smol::spawn(async move {
                supervisor
                    .run(move |message| {
                        sender.try_send(message).unwrap();
                    })
                    .await;
            });

            assert_eq!(
                receiver.recv().await.unwrap(),
                IncomingMessage {
                    nickname: "alice".into(),
                    channel: "#music".into(),
                    body: "before disconnect".into(),
                }
            );

            assert_eq!(
                receiver.recv().await.unwrap(),
                IncomingMessage {
                    nickname: "alice".into(),
                    channel: "#music".into(),
                    body: "after reconnect".into(),
                }
            );

            server.await;
            client.cancel().await;
        },
        async {
            Timer::after(Duration::from_secs(10)).await;
            panic!("Reconnection test timed out");
        },
    ));
}

#[test]
fn retries_after_registration_failure() {
    smol::block_on(future::race(
        async {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let address = listener.local_addr().unwrap();

            let server = smol::spawn(async move {
                {
                    let (mut writer, _) = listener.accept().await.unwrap();
                    let mut reader = BufReader::new(writer.clone());

                    assert_eq!(read_frame(&mut reader).await.unwrap().unwrap(), "CAP LS 302");

                    writer.write_all(b":irc.dark.fi CAP * LS :no-history\r\n").await.unwrap();
                }

                let (mut writer, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(writer.clone());

                register_client(&mut reader, &mut writer).await;

                writer
                    .write_all(b":alice!~anon@darkirc PRIVMSG #music :registration recovered\r\n")
                    .await
                    .unwrap();
            });

            let supervisor = Supervisor::new(
                address.to_string(),
                "radiobot".into(),
                "community-radio".into(),
                "#music".into(),
            );

            let (sender, receiver) = channel::bounded(4);

            let client = smol::spawn(async move {
                supervisor
                    .run(move |message| {
                        sender.try_send(message).unwrap();
                    })
                    .await;
            });

            assert_eq!(
                receiver.recv().await.unwrap(),
                IncomingMessage {
                    nickname: "alice".into(),
                    channel: "#music".into(),
                    body: "registration recovered".into(),
                }
            );

            server.await;
            client.cancel().await;
        },
        async {
            Timer::after(Duration::from_secs(10)).await;
            panic!("Registration recovery test timed out");
        },
    ));
}
