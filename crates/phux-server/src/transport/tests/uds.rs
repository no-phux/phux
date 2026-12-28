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
