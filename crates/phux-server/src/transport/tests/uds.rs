use super::*;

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
