//! Servers that greet, and then say little or nothing.

use std::net::Shutdown;
use std::time::Duration;

use bytes::BytesMut;
use phux_client_runtime::Target;
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::FromClient;
use phux_protocol::v2::server::{Done, HelloOk, Pong, ToClient};
use phux_protocol::wire::framing::split_frame;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};
use tokio::time::Instant;

use super::{Link, LinkError};

type Broke = Box<dyn std::error::Error + Send + Sync>;

const WITHIN: Duration = Duration::from_secs(2);

pub(in crate::blocks) fn welcome(features: Option<Vec<String>>) -> HelloOk {
    HelloOk {
        major: 2,
        minor: 0,
        patch: 0,
        server: wire::InstanceId::from_bytes([1; 16]),
        max_chunk_bytes: 65536,
        compression: None,
        typed_stream: None,
        typed_resumed: None,
        host: wire::HostKey::from_bytes([2; 16]),
        client: 1,
        you: None,
        features,
        within: None,
        may: None,
        held: None,
        program: "phux 0.1.0".to_owned(),
    }
}

async fn says(client: &mut UnixStream, message: impl Into<ToClient>) -> Result<(), Broke> {
    let mut out = BytesMut::new();
    let written = message.into().encode(&mut out);
    written.map_err(|why| why.to_string())?;
    Ok(client.write_all(&out).await?)
}

/// Waits for request 1 on a server that answers so many pings, and the request
/// after that if `answers`.
async fn waited(pings: u32, answers: bool) -> Result<(Result<(), LinkError>, Duration), Broke> {
    let home = tempfile::tempdir()?;
    let socket = home.path().join("s");
    let listens = UnixListener::bind(&socket)?;
    let server = tokio::spawn(async move {
        let (mut client, _) = listens.accept().await?;
        let mut heard = BytesMut::new();
        let (mut greeted, mut left) = (false, pings);
        while client.read_buf(&mut heard).await? != 0 {
            while let Some(frame) = split_frame(&mut heard)? {
                if !greeted {
                    greeted = true;
                    says(&mut client, welcome(None)).await?;
                    continue;
                }
                let message = wire::ToServer::decode(&frame.freeze());
                let message = message.map_err(|why| why.to_string())?;
                if let wire::ToServer::Client(FromClient::Ping(ping)) = message
                    && left > 0
                {
                    left -= 1;
                    says(&mut client, Pong { nonce: ping.nonce }).await?;
                    if left == 0 && answers {
                        let done = Done {
                            request_id: 1,
                            operation: None,
                        };
                        says(&mut client, done).await?;
                    }
                }
            }
        }
        Ok::<_, Broke>(())
    });
    let mut link = Link::connect(&socket, "test").await?.answers_within(WITHIN);
    let since = Instant::now();
    let said = link.finished(1).await;
    let took = since.elapsed();
    drop(link);
    server.await??;
    Ok((said, took))
}

#[tokio::test]
async fn a_request_ends_when_the_server_says_nothing() -> Result<(), Broke> {
    for pings in [0, 2] {
        let (said, took) = waited(pings, false).await?;
        assert!(matches!(said, Err(LinkError::Silent(WITHIN))), "{said:?}");
        assert!(took >= WITHIN, "{took:?}");
        // Two halves for each answer, and no third one for the question.
        let most = WITHIN * (pings + 1) + WITHIN * 2 / 5;
        assert!(took < most, "{took:?}");
    }
    Ok(())
}

/// One that asks a person, say.
#[tokio::test]
async fn a_request_that_takes_long_is_waited_for() -> Result<(), Broke> {
    let (said, took) = waited(4, true).await?;
    said?;
    assert!(took > WITHIN, "{took:?}");
    Ok(())
}

#[tokio::test]
async fn only_a_connection_that_was_made_is_said_to_break() -> Result<(), Broke> {
    let home = tempfile::tempdir()?;
    let nobody = home.path().join("s");
    let target = Target::uds(&nobody);
    let never = [
        Link::connect(&nobody, "test").await.map(drop),
        Link::answers(&target, "test").await,
    ];
    for never in never {
        let why = never.err().ok_or("nobody is there")?;
        assert!(why.is_lost(), "{why:?}");
        let why = why.to_string();
        assert!(why.contains("No such file"), "{why}");
        assert!(!why.contains("broke"), "{why}");
    }

    let (here, mut there) = UnixStream::pair()?;
    says(&mut there, welcome(None)).await?;
    let mut link = Link::over(here, "test").await?;
    // A program that another test starts may have it open for a moment.
    there.into_std()?.shutdown(Shutdown::Both)?;
    let sent = link.send(wire::client::Ping { nonce: 0 }).await;
    let why = sent.err().ok_or("it is gone")?.to_string();
    assert!(
        why.starts_with("the connection to the server broke: "),
        "{why}"
    );
    Ok(())
}
