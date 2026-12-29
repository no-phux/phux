//! The first frame on its way through the bridge, and who ssh says it comes from.

use bytes::BytesMut;
use phux_protocol::caps::ClientCapabilities;
use phux_protocol::wire::decode::Decoder;
use phux_protocol::wire::frame::{FrameKind, MAX_PRE_HELLO_FRAME_LEN};
use phux_protocol::wire::ssh_origin::SshOrigin;

use super::{forward_hello, ssh_origin_from_env};

#[tokio::test]
async fn a_backpressured_bridge_write_has_a_deadline() {
    let mut input: &[u8] = &[7; 4096];
    let (mut writer, _unread_peer) = tokio::io::duplex(1);
    let error = tokio::time::timeout(
        std::time::Duration::from_secs(1),
        super::copy_with_write_deadline(
            &mut input,
            &mut writer,
            std::time::Duration::from_millis(10),
        ),
    )
    .await
    .expect("teardown bound")
    .expect_err("write cannot finish");
    assert_eq!(error.kind(), std::io::ErrorKind::TimedOut);
}

#[tokio::test]
async fn the_write_deadline_does_not_disconnect_an_idle_bridge() {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let (mut input, mut source) = tokio::io::duplex(32);
    let (mut output, mut destination) = tokio::io::duplex(32);
    let copy = tokio::spawn(async move {
        super::copy_with_write_deadline(
            &mut input,
            &mut output,
            std::time::Duration::from_millis(10),
        )
        .await
    });
    tokio::time::sleep(std::time::Duration::from_millis(30)).await;
    assert!(!copy.is_finished(), "an idle read must not expire");
    source.write_all(b"hello").await.unwrap();
    source.shutdown().await.unwrap();
    assert_eq!(copy.await.unwrap().unwrap(), 5);
    let mut bytes = Vec::new();
    destination.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, b"hello");
}

/// A server that refuses the HELLO closes before it read what the client
/// sent next, and writing that fails. Its answer still arrives.
#[tokio::test]
async fn a_refusal_arrives_when_the_server_stopped_reading() -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let (stream, mut server) = tokio::net::UnixStream::pair()?;
    server.write_all(b"why it refuses").await?;
    drop(server);
    let hello = hello(ClientCapabilities::new());
    // The client waits for the answer. If it left, the bridge could end before
    // the answer: a program that another test starts can hold the server's end
    // for a moment, and then writing to it does not fail.
    let (waits, _client) = tokio::io::duplex(1);
    let mut output = Vec::new();
    let ended = super::splice(hello.chain(waits), &mut output, stream, None).await;
    assert_eq!(output, b"why it refuses", "{ended:?}");
    Ok(())
}

fn origin(client: &str, server: Option<&str>) -> SshOrigin {
    SshOrigin {
        client: client.parse().expect("client endpoint"),
        server: server.map(|server| server.parse().expect("server endpoint")),
    }
}

fn encoded(frame: &FrameKind) -> Vec<u8> {
    let mut buf = BytesMut::new();
    frame.encode(&mut buf);
    buf.to_vec()
}

fn hello(caps: ClientCapabilities) -> Vec<u8> {
    encoded(&FrameKind::Hello {
        client_name: "hub".to_owned(),
        protocol_major: 0,
        protocol_minor: 9,
        protocol_patch: 0,
        client_caps: caps,
    })
}

/// Decode every frame in `bytes`.
fn frames(bytes: &[u8]) -> Vec<FrameKind> {
    let mut rest = bytes;
    let mut out = Vec::new();
    while !rest.is_empty() {
        let (frame, tail) = Decoder::new(rest).read_frame().expect("a whole frame");
        out.push(frame);
        rest = tail;
    }
    out
}

fn hello_origin(frame: &FrameKind) -> Option<SshOrigin> {
    let FrameKind::Hello { client_caps, .. } = frame else {
        panic!("expected HELLO, got {frame:?}");
    };
    client_caps.ssh_origin
}

#[test]
fn the_origin_comes_from_ssh_connection() {
    assert_eq!(
        ssh_origin_from_env(Some("203.0.113.5 52144 198.51.100.7 22"), None),
        Some(origin("203.0.113.5:52144", Some("198.51.100.7:22")))
    );
    assert_eq!(
        ssh_origin_from_env(Some("2001:db8::1 40000 2001:db8::2 2222"), None),
        Some(origin("[2001:db8::1]:40000", Some("[2001:db8::2]:2222")))
    );
    assert_eq!(
        ssh_origin_from_env(Some("fe80::1%en0 40000 fe80::2%en0 22"), None),
        Some(origin("[fe80::1]:40000", Some("[fe80::2]:22"))),
        "a zone suffix is dropped"
    );
}

#[test]
fn ssh_connection_wins_and_ssh_client_is_the_fallback() {
    let both = ssh_origin_from_env(
        Some("203.0.113.5 52144 198.51.100.7 22"),
        Some("10.0.0.9 1 22"),
    );
    assert_eq!(
        both,
        Some(origin("203.0.113.5:52144", Some("198.51.100.7:22")))
    );
    assert_eq!(
        ssh_origin_from_env(None, Some("203.0.113.5 52144 22")),
        Some(origin("203.0.113.5:52144", None)),
        "SSH_CLIENT names no server address"
    );
    assert_eq!(
        ssh_origin_from_env(Some("garbage"), Some("203.0.113.5 52144 22")),
        Some(origin("203.0.113.5:52144", None))
    );
}

#[test]
fn outside_ssh_or_on_a_bad_value_nothing_is_announced() {
    assert_eq!(ssh_origin_from_env(None, None), None);
    for bad in [
        "",
        "203.0.113.5",
        "host 1 2 3",
        "203.0.113.5 99999 1.2.3.4 22",
    ] {
        assert_eq!(ssh_origin_from_env(Some(bad), Some(bad)), None, "{bad:?}");
    }
}

#[tokio::test]
async fn the_hello_is_stamped_and_the_rest_left_for_the_splice() {
    let want = origin("203.0.113.5:52144", Some("198.51.100.7:22"));
    let mut input_bytes = hello(ClientCapabilities::new());
    input_bytes.extend_from_slice(b"after hello");
    let mut input = input_bytes.as_slice();
    let mut output = Vec::new();
    forward_hello(&mut input, &mut output, Some(want))
        .await
        .expect("forwards");
    let sent = frames(&output);
    assert_eq!(sent.len(), 1);
    assert_eq!(hello_origin(&sent[0]), Some(want));
    assert_eq!(input, b"after hello", "nothing past HELLO is consumed");
}

#[tokio::test]
async fn pings_before_hello_pass_unchanged() {
    let want = origin("203.0.113.5:1", None);
    let ping = encoded(&FrameKind::Ping { nonce: 9 });
    let mut input_bytes = ping.clone();
    input_bytes.extend(hello(ClientCapabilities::new()));
    let mut input = input_bytes.as_slice();
    let mut output = Vec::new();
    forward_hello(&mut input, &mut output, Some(want))
        .await
        .expect("forwards");
    assert!(
        output.starts_with(&ping),
        "the PING is forwarded first, as sent"
    );
    let sent = frames(&output);
    assert_eq!(sent.len(), 2);
    assert_eq!(hello_origin(&sent[1]), Some(want));
}

/// Security regression: a HELLO padded to the pre-HELLO cap, so that the
/// bridge's own stamp no longer fits, must still leave without the remote
/// client's forged origin. The bridge never forwards the original frame.
#[tokio::test]
async fn an_oversized_hello_loses_its_forged_origin() {
    let cap = usize::try_from(MAX_PRE_HELLO_FRAME_LEN).expect("fits");
    let mut frame = hello(ClientCapabilities::new().with_ssh_origin(origin("1.2.3.4:1", None)));
    // Pad the body to exactly the cap with an unknown field: id 42 (1
    // byte), wire type (1 byte), and a 2-byte varint length.
    let pad = cap - (frame.len() - 4) - 4;
    let mut extra = BytesMut::new();
    phux_protocol::wire::encode::Encoder::new(&mut extra).write_field(42, &vec![0; pad]);
    frame.extend_from_slice(&extra);
    let length = u32::try_from(frame.len() - 4).expect("fits");
    frame[..4].copy_from_slice(&length.to_be_bytes());
    assert_eq!(frame.len() - 4, cap, "padded to exactly the cap");

    let bridge = origin("[2001:db8::1]:40000", Some("[2001:db8::2]:2222"));
    let mut input = frame.as_slice();
    let mut output = Vec::new();
    forward_hello(&mut input, &mut output, Some(bridge))
        .await
        .expect("forwards");
    let sent = frames(&output);
    assert_eq!(sent.len(), 1);
    assert_eq!(
        hello_origin(&sent[0]),
        None,
        "the forged origin is gone and the stamp did not fit"
    );
}

#[tokio::test]
async fn opening_frame_past_pre_hello_cap_passes_header_without_buffering_body()
-> std::io::Result<()> {
    let over = (MAX_PRE_HELLO_FRAME_LEN + 1).to_be_bytes();
    let bytes = [over[0], over[1], over[2], over[3], 0x01, 0xff];
    let mut input = &bytes[..];
    let mut output = Vec::new();
    forward_hello(&mut input, &mut output, Some(origin("203.0.113.5:1", None))).await?;
    assert_eq!(output, over);
    assert_eq!(input, [0x01, 0xff]);
    Ok(())
}

/// Without an ssh environment the bridge still strips a client's own claim.
#[tokio::test]
async fn a_remote_clients_own_origin_is_removed() {
    let forged = hello(ClientCapabilities::new().with_ssh_origin(origin("10.0.0.1:1", None)));
    let mut input = forged.as_slice();
    let mut output = Vec::new();
    forward_hello(&mut input, &mut output, None)
        .await
        .expect("forwards");
    assert_eq!(output, hello(ClientCapabilities::new()));
}

#[tokio::test]
async fn bytes_that_are_not_a_frame_pass_unchanged() {
    let bytes = [0u8, 0, 0, 0, 0x01, 0xff];
    let mut input = &bytes[..];
    let mut output = Vec::new();
    forward_hello(&mut input, &mut output, Some(origin("203.0.113.5:1", None)))
        .await
        .expect("forwards");
    assert_eq!(output, [0, 0, 0, 0], "the zero-length header goes through");
    assert_eq!(input, [0x01, 0xff], "and the splice carries the rest");
}
