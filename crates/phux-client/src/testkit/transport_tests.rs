//! Peer shutdown is not malformed input; partial and invalid frames still are.

use phux_protocol::wire::frame::FrameKind;
use tokio::io::AsyncWriteExt;
use tokio::net::UnixStream;

use super::FrameLink;

#[tokio::test]
async fn closing_with_unread_server_frames_is_a_hangup() {
    let (client, server) = UnixStream::pair().expect("socket pair");
    let mut client = FrameLink::new(client);
    let mut server = FrameLink::new(server);
    // Finish writes before closing, so unread output is guaranteed rather than
    // dependent on the scheduling of the CLI's last event and its exit.
    server.send(&FrameKind::Ping { nonce: 7 }).await;
    client.send(&FrameKind::Pong { nonce: 7 }).await;
    drop(client);

    assert_eq!(server.recv().await, Some(FrameKind::Pong { nonce: 7 }));
    // Linux reports ECONNRESET here, whereas macOS reports EOF. Both mean the
    // peer hung up, and neither may discard the complete frame above.
    assert_eq!(server.recv().await, None);
}

#[tokio::test]
async fn a_clean_frame_boundary_eof_is_a_hangup() {
    let (client, server) = UnixStream::pair().expect("socket pair");
    drop(client);
    assert_eq!(FrameLink::new(server).recv().await, None);
}

async fn receive_bytes(bytes: &[u8], unread_output: bool) {
    let (mut client, server) = UnixStream::pair().expect("socket pair");
    let mut server = FrameLink::new(server);
    if unread_output {
        server.send(&FrameKind::Ping { nonce: 7 }).await;
    }
    client.write_all(bytes).await.expect("write raw frame");
    drop(client);
    server.recv().await;
}

#[tokio::test]
#[should_panic(expected = "scripted server failed reading a frame header")]
async fn a_truncated_header_is_not_a_hangup() {
    receive_bytes(&[0], false).await;
}

#[tokio::test]
#[should_panic(expected = "scripted server failed reading a frame header")]
async fn a_truncated_header_with_unread_output_is_not_a_hangup() {
    receive_bytes(&[0], true).await;
}

#[tokio::test]
#[should_panic(expected = "scripted server failed reading a frame body")]
async fn a_truncated_body_is_not_a_hangup() {
    let mut encoded = bytes::BytesMut::new();
    FrameKind::Ping { nonce: 7 }.encode(&mut encoded);
    receive_bytes(&encoded[..encoded.len() - 1], false).await;
}

#[tokio::test]
#[should_panic(expected = "scripted server failed reading a frame body")]
async fn a_truncated_body_with_unread_output_is_not_a_hangup() {
    let mut encoded = bytes::BytesMut::new();
    FrameKind::Ping { nonce: 7 }.encode(&mut encoded);
    receive_bytes(&encoded[..encoded.len() - 1], true).await;
}

#[tokio::test]
#[should_panic(expected = "client sent a valid frame header")]
async fn an_invalid_frame_length_is_not_a_hangup() {
    receive_bytes(&[0; super::LENGTH_PREFIX], false).await;
}

#[tokio::test]
#[should_panic(expected = "client sent an undecodable frame")]
async fn an_invalid_frame_body_is_not_a_hangup() {
    receive_bytes(&[0, 0, 0, 1, 0xff], false).await;
}
