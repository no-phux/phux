use super::*;

#[test]
fn only_the_native_workspace_reads_a_status_line_before_frames() {
    use std::io::{Read, Write};
    for workspace in [false, true] {
        let (mut phone, mut local) = bridge(if workspace { "\n" } else { "" }).unwrap();
        local.write_all(b"\0\0\0\x01x").unwrap();
        drop(local);
        let mut bytes = Vec::new();
        phone.read_to_end(&mut bytes).unwrap();
        let expected: &[u8] = if workspace {
            b"\n\0\0\0\x01x"
        } else {
            b"\0\0\0\x01x"
        };
        assert_eq!(bytes, expected);
    }
}

#[test]
fn a_computer_that_answers_without_its_phux_is_named_in_the_workspace() {
    use std::io::Read;
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let target = Target::quic(free.local_addr().unwrap().to_string());
    drop(free);
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let why = runtime
        .block_on(Way::dial(&target, Duration::from_millis(200)))
        .unwrap_err();
    let mut said = String::new();
    let mut way = no_way(&why, true).unwrap();
    way.read_to_string(&mut said).unwrap();
    assert_eq!(said, "lost The computer answers, but phux does not\n");
    assert!(no_way(&why, false).is_none());
    let silent = WayError::Broke(std::io::ErrorKind::TimedOut.into());
    assert!(no_way(&silent, true).is_none());
}

#[test]
fn a_fresh_key_per_confirmation_and_no_unenrolled_dial() {
    let link = format!(
        "https://phux.sh/connect?url=wss://mini:8787&quic=quic://mini:8788&fp={}&ca=sha256:{}&token={}&enroll={}",
        "ab".repeat(32),
        "cd".repeat(32),
        "ef".repeat(32),
        "12".repeat(32)
    );
    let request = prepare(link.as_bytes()).unwrap();
    let key = Key::read(&request).unwrap();
    assert_eq!(
        request["code"],
        pairing_code(&"12".repeat(32), key.as_ref()).unwrap()
    );
    assert_ne!(
        key.id(),
        Key::read(&prepare(link.as_bytes()).unwrap()).unwrap().id()
    );
    assert!(phone::authenticated(&request).is_none());
    assert!(prepare(link.replace("&ca=", "&missing=").as_bytes()).is_none());
    assert!(prepare(b"phux://connect?enroll=broken").is_none());
}

#[tokio::test(flavor = "current_thread")]
async fn relay_keeps_frame_boundaries_and_closes_with_the_page() {
    use tokio::net::UnixStream;
    let (page, local) = UnixStream::pair().unwrap();
    let (remote, server) = UnixStream::pair().unwrap();
    let mut page = Way::unix(page);
    let mut server = Way::unix(server);
    let exchange = async {
        page.queue(vec![0, 0, 0, 2, 1, 2].into());
        page.queue(vec![0, 0, 0, 1, 3].into());
        page.flush().await.unwrap();
        for _ in 0..2 {
            let frame = server.next().await.unwrap().unwrap();
            server.queue(frame);
            server.flush().await.unwrap();
        }
        assert_eq!(
            &page.next().await.unwrap().unwrap()[..],
            &[0, 0, 0, 2, 1, 2]
        );
        assert_eq!(&page.next().await.unwrap().unwrap()[..], &[0, 0, 0, 1, 3]);
        drop(page);
        assert!(server.next().await.unwrap().is_none());
    };
    tokio::time::timeout(Duration::from_secs(5), async {
        let relayed = async {
            let mut local = Way::unix(local);
            relay(&mut local, &mut Way::unix(remote)).await;
        };
        tokio::join!(relayed, exchange);
    })
    .await
    .unwrap();
}

const FRAME: &[u8] = b"\0\0\0\x01x";
const SOON: Duration = Duration::from_secs(5);

/// The phone's end of a way to `server`, once it is dialed, and the server's.
/// The server keeps its stream, as `phux` does until it closes the connection: a dropped one ends first,
/// without a reason.
async fn dialed(
    server: &quinn::Endpoint,
    workspace: bool,
) -> (
    tokio::net::UnixStream,
    quinn::Connection,
    (quinn::SendStream, quinn::RecvStream),
) {
    let mut target = Target::quic(server.local_addr().unwrap().to_string());
    target.token = Some("ab".repeat(32));
    let ours = tokio::task::spawn_blocking(move || dial(&target, workspace).unwrap());
    let peer = async {
        let peer = server.accept().await.unwrap().await.unwrap();
        let (send, mut token) = peer.accept_bi().await.unwrap();
        token.read_exact(&mut [0; 4 + 32]).await.unwrap();
        (peer, (send, token))
    };
    let (ours, (peer, stream)) = tokio::join!(ours, peer);
    let ours = ours.unwrap();
    ours.set_nonblocking(true).unwrap();
    (
        tokio::net::UnixStream::from_std(ours).unwrap(),
        peer,
        stream,
    )
}

/// QUIC says no only after the stream is open, so the dial succeeded.
#[tokio::test]
async fn a_pairing_that_quic_refuses_late_is_refused_and_not_lost() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let dir = tempfile::tempdir().unwrap();
    let server = quictun::testing::quic_server(dir.path(), b"phux-quic/1");
    for workspace in [false, true] {
        let heard = async {
            let (mut ours, peer, _stream) = dialed(&server, workspace).await;
            ours.write_all(FRAME).await.unwrap();
            peer.close(quictun::tunnel::AUTH_FAILED_CODE.into(), b"unauthorized");
            let mut heard = vec![0; REFUSED.len() + usize::from(workspace)];
            ours.read_exact(&mut heard).await.unwrap();
            // It is still there for a client that has not read it yet.
            ours.write_all(FRAME).await.unwrap();
            heard
        };
        let heard = tokio::time::timeout(SOON, heard).await.unwrap();
        let first: &[u8] = if workspace { b"\n" } else { b"" };
        assert_eq!(heard, [first, REFUSED].concat());
    }
}

#[test]
fn a_refused_dial_says_only_that() {
    use std::io::Read;
    let mut heard = Vec::new();
    refused().unwrap().read_to_end(&mut heard).unwrap();
    assert_eq!(heard, REFUSED);
}

/// The server's own idle timeout is half a minute.
#[tokio::test]
async fn the_server_hears_at_once_that_the_phone_left() {
    let dir = tempfile::tempdir().unwrap();
    let server = quictun::testing::quic_server(dir.path(), b"phux-quic/1");
    let left = async {
        let (ours, peer, _stream) = dialed(&server, false).await;
        drop(ours);
        peer.closed().await
    };
    let why = tokio::time::timeout(SOON, left).await.unwrap();
    assert!(
        matches!(why, quinn::ConnectionError::ApplicationClosed(_)),
        "{why}"
    );
}
