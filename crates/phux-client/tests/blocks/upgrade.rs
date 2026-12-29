//! `phux upgrade`, with a server that is slow, or that ends.

use std::time::Duration;

use bytes::BytesMut;
use phux_client::blocks::{LinkError, Upgraded, upgrade};
use phux_protocol::v2::host::{JSON, UpgradeAnswer};
use phux_protocol::v2::{
    FromClient, HostKey, InstanceId, Opaque, ToClient, ToServer, VERSION, server,
};
use phux_protocol::wire::framing::split_frame;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{UnixListener, UnixStream};

pub(crate) async fn hears(client: &mut UnixStream) -> FromClient {
    let mut bytes = BytesMut::new();
    loop {
        if let Some(frame) = split_frame(&mut bytes).unwrap() {
            let ToServer::Client(message) = ToServer::decode(&frame.freeze()).unwrap() else {
                panic!("a creator's message")
            };
            return message;
        }
        assert_ne!(client.read_buf(&mut bytes).await.unwrap(), 0, "it hung up");
    }
}

pub(crate) async fn says(client: &mut UnixStream, message: impl Into<ToClient>) {
    let mut bytes = BytesMut::new();
    message.into().encode(&mut bytes).unwrap();
    client.write_all(&bytes).await.unwrap();
}

pub(crate) async fn greets(client: &mut UnixStream, process: u8) {
    assert!(matches!(hears(client).await, FromClient::Hello(_)));
    let hello = server::HelloOk {
        major: VERSION.major,
        minor: VERSION.minor,
        patch: VERSION.patch,
        server: InstanceId::from_bytes([process; 16]),
        max_chunk_bytes: 1 << 16,
        compression: None,
        typed_stream: None,
        typed_resumed: None,
        host: HostKey::from_bytes([1; 16]),
        client: 1,
        you: None,
        features: None,
        program: "0".to_owned(),
        within: None,
        may: None,
        held: None,
    };
    says(client, hello).await;
}

/// The one that is replaced: it says that it begins, and hangs up.
async fn begins(listener: &UnixListener) {
    let (mut client, _) = listener.accept().await.unwrap();
    greets(&mut client, 1).await;
    let FromClient::BlockCall(call) = hears(&mut client).await else {
        panic!("it did not ask for an upgrade")
    };
    let answer = UpgradeAnswer {
        began: true,
        ends: Vec::new(),
    };
    let answer = server::BlockResult {
        request_id: call.request_id,
        result: Opaque::new(JSON, serde_json::to_vec(&answer).unwrap()),
        operation: None,
    };
    says(&mut client, answer).await;
}

/// However much it has to take over.
#[tokio::test(start_paused = true)]
async fn a_new_server_may_take_its_time() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("phux2.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = async {
        begins(&listener).await;
        // The old one takes this with it.
        drop(listener.accept().await.unwrap());
        let (mut client, _) = listener.accept().await.unwrap();
        tokio::time::advance(Duration::from_secs(600)).await;
        greets(&mut client, 2).await;
    };
    let (upgraded, ()) = tokio::join!(upgrade(&socket, &[]), server);
    assert!(matches!(upgraded, Ok(Upgraded::Done)), "{upgraded:?}");
}

#[tokio::test(start_paused = true)]
async fn a_server_that_ended_is_not_waited_for() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("phux2.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let server = async {
        begins(&listener).await;
        drop(listener);
    };
    let (upgraded, ()) = tokio::join!(upgrade(&socket, &[]), server);
    assert!(
        matches!(upgraded, Err(LinkError::Unreached(_))),
        "{upgraded:?}"
    );
}
