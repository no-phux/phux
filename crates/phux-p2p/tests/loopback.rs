//! Two endpoints and a real relay on this computer.

#![allow(
    clippy::expect_used,
    clippy::panic,
    reason = "helpers of tests fail the test"
)]

use std::io;
use std::net::SocketAddr;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;
use std::time::Duration;

use phux_p2p::{Asked, Config, Endpoint, Error, Network, Relay, RelayIo, RelaySocket, Reset};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

const LONG: Duration = Duration::from_secs(10);

/// A relay of blood-p2p, from the same prefix as the library.
struct Server {
    child: Child,
    url: String,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free() -> u16 {
    let socket = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    socket.local_addr().expect("addr").port()
}

async fn relay() -> Server {
    let dir = option_env!("PHUX_P2P_DIR").unwrap_or_else(|| panic!("built without PHUX_P2P_DIR"));
    let port = free();
    let child = Command::new(std::path::Path::new(dir).join("bin/p2p-relay"))
        .env("INFERNO_PUBLIC_IP", "127.0.0.1")
        .env("TURN_BIND_IP", "127.0.0.1")
        .env("TURN_PORT", free().to_string())
        .env("TURN_AUTH_SECRET", "01".repeat(32))
        .env("TURN_NONCE_SECRET", "02".repeat(32))
        .env("HTTP_LISTEN_ADDR", format!("127.0.0.1:{port}"))
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("p2p-relay");
    let server = Server {
        child,
        url: format!("ws://127.0.0.1:{port}/ws"),
    };
    tokio::time::timeout(LONG, async {
        while tokio::net::TcpStream::connect(("127.0.0.1", port))
            .await
            .is_err()
        {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("the relay listens");
    server
}

struct Plain;

impl Network for Plain {
    fn relay<'a>(&'a self, url: &'a str) -> Asked<'a, io::Result<RelaySocket>> {
        Box::pin(async move {
            let host = url.trim_start_matches("ws://").trim_end_matches("/ws");
            let tcp: Box<dyn RelayIo> = Box::new(tokio::net::TcpStream::connect(host).await?);
            tokio_tungstenite::client_async(url, tcp)
                .await
                .map(|(socket, _)| socket)
                .map_err(io::Error::other)
        })
    }
    fn stun<'a>(&'a self, _: &'a str) -> Asked<'a, Option<SocketAddr>> {
        Box::pin(async { None })
    }
}

async fn endpoint(server: &Server, secret: u8, accepts: bool, bind: &str) -> Endpoint {
    let endpoint = Endpoint::start(Config {
        secret: [secret; 32],
        protocol: "phux-test/1".to_owned(),
        accepts,
        relays: vec![server.url.clone()],
        bind: Some(bind.parse().expect("addr")),
        network: Arc::new(Plain),
    })
    .await
    .expect("endpoint");
    let mut relay = endpoint.relay();
    tokio::time::timeout(
        LONG,
        relay.wait_for(|relay| matches!(relay, Relay::Ready(_))),
    )
    .await
    .expect("the relay answers")
    .expect("the endpoint runs");
    endpoint
}

/// Gives back all that comes on each stream.
fn echoes(endpoint: &Endpoint) {
    let endpoint = endpoint.clone();
    tokio::spawn(async move {
        while let Some(stream) = endpoint.accept().await {
            tokio::spawn(async move {
                let (mut from, mut to) = tokio::io::split(stream);
                let _ = tokio::io::copy(&mut from, &mut to).await;
                let _ = to.shutdown().await;
            });
        }
    });
}

async fn there_and_back(stream: phux_p2p::Stream, len: usize) {
    let sent: Vec<u8> = (0..len)
        .map(|i| u8::try_from(i % 251).expect("byte"))
        .collect();
    let (mut from, mut to) = tokio::io::split(stream);
    let copy = sent.clone();
    let writes = tokio::spawn(async move {
        to.write_all(&copy).await.expect("write");
        to.shutdown().await.expect("finish");
        to
    });
    let mut back = Vec::new();
    from.read_to_end(&mut back).await.expect("read");
    drop(writes.await.expect("the writer"));
    assert!(back == sent, "{} bytes came back of {len}", back.len());
}

#[tokio::test]
async fn bytes_cross_and_the_way_becomes_direct() {
    let relay = relay().await;
    let server = endpoint(&relay, 1, true, "127.0.0.1:0").await;
    let client = endpoint(&relay, 2, false, "127.0.0.1:0").await;
    echoes(&server);
    let connection = client.connect(server.id(), LONG).await.expect("connect");
    let streams = [1, 70_000, 3 << 20].map(|len| {
        let connection = connection.clone();
        tokio::spawn(async move {
            there_and_back(connection.open().await.expect("open"), len).await;
        })
    });
    for stream in streams {
        tokio::time::timeout(LONG * 2, stream)
            .await
            .expect("in time")
            .expect("whole");
    }
    tokio::time::timeout(LONG, async {
        while !connection.is_direct() {
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .expect("direct");
    client.close().await;
    server.close().await;
}

/// The two can't reach each other, so all of it goes through the relay.
#[tokio::test]
async fn bytes_cross_through_the_relay_alone() {
    let relay = relay().await;
    let server = endpoint(&relay, 3, true, "127.0.0.1:0").await;
    let client = endpoint(&relay, 4, false, "[::1]:0").await;
    echoes(&server);
    let connection = client.connect(server.id(), LONG).await.expect("connect");
    let stream = connection.open().await.expect("open");
    tokio::time::timeout(LONG * 2, there_and_back(stream, 1 << 20))
        .await
        .expect("in time");
    assert!(!connection.is_direct());
}

#[tokio::test]
async fn two_dials_share_a_connection_and_one_of_them_leaves() {
    let relay = relay().await;
    let server = endpoint(&relay, 5, true, "127.0.0.1:0").await;
    let client = endpoint(&relay, 6, false, "127.0.0.1:0").await;
    echoes(&server);
    let (first, second) = tokio::join!(
        client.connect(server.id(), LONG),
        client.connect(server.id(), LONG)
    );
    let (first, second) = (first.expect("first"), second.expect("second"));
    there_and_back(first.open().await.expect("open"), 10).await;
    drop(first);
    there_and_back(second.open().await.expect("still there"), 10).await;
    drop(second);
    let again = client
        .connect(server.id(), LONG)
        .await
        .expect("dialed anew");
    there_and_back(again.open().await.expect("open"), 10).await;
}

#[tokio::test]
async fn a_reset_brings_its_code() {
    let relay = relay().await;
    let server = endpoint(&relay, 7, true, "127.0.0.1:0").await;
    let client = endpoint(&relay, 8, false, "127.0.0.1:0").await;
    let refuses = server.clone();
    tokio::spawn(async move {
        let mut stream = refuses.accept().await.expect("stream");
        let _ = stream.read_u8().await;
        stream.reset(77);
    });
    let connection = client.connect(server.id(), LONG).await.expect("connect");
    let mut stream = connection.open().await.expect("open");
    stream.write_all(b"?").await.expect("write");
    let error = tokio::time::timeout(LONG, stream.read_u8())
        .await
        .expect("in time");
    assert_eq!(Reset::of(&error.expect_err("reset")), Some(Reset(77)));
}

/// Nobody reads, so the writer has to wait, and nothing grows without end.
#[tokio::test]
async fn a_slow_reader_holds_the_writer_back() {
    let relay = relay().await;
    let server = endpoint(&relay, 9, true, "127.0.0.1:0").await;
    let client = endpoint(&relay, 10, false, "127.0.0.1:0").await;
    let connection = client.connect(server.id(), LONG).await.expect("connect");
    let mut stream = connection.open().await.expect("open");
    let mut written = 0_usize;
    let chunk = vec![7_u8; 64 * 1024];
    while let Ok(wrote) = tokio::time::timeout(Duration::from_secs(2), stream.write(&chunk)).await {
        written += wrote.expect("write");
        assert!(written < 64 << 20, "the writer never waits");
    }
    let mut reader = server.accept().await.expect("stream");
    stream.shutdown().await.expect("finish");
    let mut all = Vec::new();
    tokio::time::timeout(LONG * 2, reader.read_to_end(&mut all))
        .await
        .expect("in time")
        .expect("read");
    assert_eq!(all.len(), written);
}

#[tokio::test]
async fn nobody_there_is_unreachable_and_a_dialer_takes_no_calls() {
    let relay = relay().await;
    let client = endpoint(&relay, 11, false, "127.0.0.1:0").await;
    let other = endpoint(&relay, 12, false, "127.0.0.1:0").await;
    let short = Duration::from_secs(2);
    for id in [[9_u8; 32], other.id()] {
        let refused = client.connect(id, short).await.map(drop);
        assert_eq!(refused, Err(Error::Unreachable));
    }
}

/// Who writes and leaves at once loses nothing.
#[tokio::test]
async fn what_was_written_arrives_after_the_writer_left() {
    let relay = relay().await;
    let server = endpoint(&relay, 13, true, "127.0.0.1:0").await;
    let client = endpoint(&relay, 14, false, "127.0.0.1:0").await;
    let connection = client.connect(server.id(), LONG).await.expect("connect");
    let mut stream = connection.open().await.expect("open");
    let sent = vec![3_u8; 2 << 20];
    stream.write_all(&sent).await.expect("write");
    drop((stream, connection, client));
    let mut reader = server.accept().await.expect("stream");
    let mut all = Vec::new();
    tokio::time::timeout(LONG, reader.read_to_end(&mut all))
        .await
        .expect("in time")
        .expect("read");
    assert!(all == sent, "{} bytes arrived", all.len());
}

/// phux's addresses hold a server's public key and not its id.
#[tokio::test]
async fn an_id_follows_from_the_public_key() {
    let relay = relay().await;
    let server = endpoint(&relay, 1, true, "127.0.0.1:0").await;
    // The public key of a secret of 32 ones, by another implementation (RFC 8032).
    let key = "8a88e3dd7409f195fd52db2d3cba5d72ca6709bf1d94121bf3748801b40f6f5c";
    let key: Vec<u8> = (0..32)
        .map(|i| u8::from_str_radix(&key[i * 2..i * 2 + 2], 16).expect("hex"))
        .collect();
    let key = key.try_into().expect("32 bytes");
    assert_eq!(phux_p2p::id_of(&key), server.id());
}
