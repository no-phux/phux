use super::*;

/// The client loop drops `read_frame` whenever another `select!` arm
/// wins. A frame split across that drop must still arrive whole, or the
/// stream desynchronises and payload bytes are parsed as frames.
#[tokio::test]
async fn a_dropped_read_loses_no_bytes() {
    let (client, server) = tokio::net::UnixStream::pair().unwrap();
    let (server_read, _server_write) = server.into_split();
    let mut reader = UdsReader {
        reader: server_read,
        frames: FrameAssembler::default(),
    };
    let mut client = client;
    let frame = [0_u8, 0, 0, 6, 0xaa, 1, 2, 3, 4, 5];
    client.write_all(&frame[..7]).await.unwrap();
    let cancelled = tokio::time::timeout(Duration::from_millis(50), reader.read_frame()).await;
    assert!(cancelled.is_err(), "half a frame must not complete a read");
    client.write_all(&frame[7..]).await.unwrap();
    let read = tokio::time::timeout(Duration::from_secs(5), reader.read_frame())
        .await
        .expect("the rest of the frame completes the read")
        .unwrap()
        .expect("one frame");
    assert_eq!(&read[..], &frame[..]);
    drop(client);
    assert!(reader.read_frame().await.unwrap().is_none(), "clean EOF");
}

/// A bare length header commits no more memory than the bytes that
/// actually arrived: a peer cannot pin a maximum-size frame buffer with
/// four bytes.
#[tokio::test]
async fn a_bare_header_does_not_reserve_the_whole_frame() {
    let (mut client, server) = tokio::net::UnixStream::pair().unwrap();
    let (server_read, _server_write) = server.into_split();
    let mut reader = UdsReader {
        reader: server_read,
        frames: FrameAssembler::default(),
    };
    let max = phux_protocol::wire::frame::MAX_FRAME_LEN;
    client.write_all(&max.to_be_bytes()).await.unwrap();
    let pending = tokio::time::timeout(Duration::from_millis(50), reader.read_frame()).await;
    assert!(pending.is_err());
    assert!(
        reader.frames.buf.capacity() < 1024 * 1024,
        "reserved {} bytes for a 4-byte header",
        reader.frames.buf.capacity()
    );
}

/// A capped read rejects an oversized header immediately without reserving
/// past the cap, and preserves any pipelined frame once the cap is raised.
#[tokio::test]
async fn a_capped_read_rejects_oversized_headers_and_allows_pipelined_upgrade() {
    use phux_protocol::wire::frame::{MAX_FRAME_LEN, MAX_PRE_HELLO_FRAME_LEN};

    let (mut client, server) = tokio::net::UnixStream::pair().unwrap();
    let (server_read, _server_write) = server.into_split();
    let mut reader = UdsReader {
        reader: server_read,
        frames: FrameAssembler::default(),
    };
    let over = MAX_PRE_HELLO_FRAME_LEN + 1;
    client.write_all(&over.to_be_bytes()).await.unwrap();
    let err = reader
        .read_frame_capped(MAX_PRE_HELLO_FRAME_LEN)
        .await
        .expect_err("header past pre-HELLO cap must fail immediately");
    let violation = err
        .get_ref()
        .and_then(|source| source.downcast_ref::<framing::FramingError>())
        .copied()
        .expect("typed framing violation");
    assert_eq!(
        violation,
        framing::FramingError::ExceedsCap {
            length: over,
            max: MAX_PRE_HELLO_FRAME_LEN,
        }
    );
    assert!(
        reader.frames.buf.capacity() <= LENGTH_PREFIX + MAX_PRE_HELLO_FRAME_LEN as usize + 64,
        "reserved {} bytes under a {} byte cap",
        reader.frames.buf.capacity(),
        MAX_PRE_HELLO_FRAME_LEN,
    );

    // Pipelining: small frame then a post-HELLO frame larger than the pre-HELLO cap.
    let (mut client, server) = tokio::net::UnixStream::pair().unwrap();
    let (server_read, _server_write) = server.into_split();
    let mut reader = UdsReader {
        reader: server_read,
        frames: FrameAssembler::default(),
    };
    let small = [0_u8, 0, 0, 2, 0x01, 0x42];
    let big_len = MAX_PRE_HELLO_FRAME_LEN + 128;
    let mut big = Vec::with_capacity(LENGTH_PREFIX + big_len as usize);
    big.extend_from_slice(&big_len.to_be_bytes());
    big.resize(LENGTH_PREFIX + big_len as usize, 0x55);
    let mut wire = Vec::with_capacity(small.len() + big.len());
    wire.extend_from_slice(&small);
    wire.extend_from_slice(&big);
    let writer = tokio::spawn(async move {
        client.write_all(&wire).await.unwrap();
    });

    let first = reader
        .read_frame_capped(MAX_PRE_HELLO_FRAME_LEN)
        .await
        .unwrap()
        .expect("small frame");
    assert_eq!(&first[..], &small[..]);
    let second = reader
        .read_frame_capped(MAX_FRAME_LEN)
        .await
        .unwrap()
        .expect("pipelined post-HELLO frame");
    assert_eq!(&second[..], &big[..]);
    writer.await.unwrap();
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
#[tokio::test]
async fn uds_peer_identity_contains_kernel_attested_process_id() {
    let directory = tempfile::tempdir().expect("private socket directory");
    let socket = directory.path().join("peer.sock");
    let listener = tokio::net::UnixListener::bind(&socket).expect("bind socket");
    let _client = tokio::net::UnixStream::connect(&socket)
        .await
        .expect("connect socket");
    let (stream, _) = listener.accept().await.expect("accept socket");
    let peer = peer_identity_from_uds(&stream).expect("kernel peer credentials");
    assert_eq!(peer.uid, rustix::process::geteuid().as_raw());
    assert_eq!(peer.pid, Some(std::process::id()));
}

/// A client that hangs up before the server accepts surfaces as
/// `NotConnected` (Darwin's `getpeereid` answers ENOTCONN), which the accept
/// loop logs as a peer that left, not a failed accept.
#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_peer_gone_before_accept_reads_as_not_connected() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("s");
    let listener = UdsListener::new(tokio::net::UnixListener::bind(&path).unwrap());
    drop(std::os::unix::net::UnixStream::connect(&path).unwrap());
    let Err(err) = listener.accept().await else {
        panic!("a gone peer has no identity to accept");
    };
    assert_eq!(err.kind(), io::ErrorKind::NotConnected);
}
