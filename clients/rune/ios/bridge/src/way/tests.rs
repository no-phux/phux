use std::time::Duration;

use super::*;

const ONE: &[u8] = b"\0\0\0\x02ab";
const TWO: &[u8] = b"\0\0\0\x01c";
const LONG: Duration = Duration::from_secs(5);

#[test]
fn each_pipe_traces_its_own_real_dial() {
    // The subscriber must reach the pipe's worker, so isolate it in a process.
    const CHILD: &str = "BLOOD_PIPE_TRACE_CHILD";
    if std::env::var_os(CHILD).is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "way::tests::each_pipe_traces_its_own_real_dial"])
            .env(CHILD, "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let path = std::env::temp_dir().join(format!("blood-pipe-{}.jsonl", std::process::id()));
    crate::diagnostics::start(&path).unwrap();
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap()
        .block_on(async {
            for _ in 0..2 {
                tokio::time::timeout(LONG, reject_upgrade()).await.unwrap();
            }
        });
    crate::diagnostics::finish().unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_file(path.with_extension("status.json")).unwrap();
    std::fs::remove_file(path).unwrap();
    let rows: Vec<serde_json::Value> = text
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let phases = [
        "attempt_started",
        "dial_started",
        "dial_plan_started",
        "dial_plan_ready",
        "over_ws",
        "ws_resolve",
        "ws_tcp_connect",
        "ws_upgrade",
    ];
    assert_eq!(rows.len(), 2 * phases.len(), "{text}");
    assert_ne!(rows[0]["connection"], rows[phases.len()]["connection"]);
    for attempt in rows.chunks_exact(phases.len()) {
        for (row, phase) in attempt.iter().zip(phases) {
            assert_eq!(row["connection"], attempt[0]["connection"]);
            assert_eq!(row["attempt"], 1);
            assert_eq!(row["phase"], phase);
        }
    }
}

async fn reject_upgrade() {
    use std::os::fd::FromRawFd;
    let server = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = server.local_addr().unwrap();
    let config = std::ffi::CString::new(format!(r#"{{"endpoint":"ws://{addr}"}}"#)).unwrap();
    // SAFETY: borrow the configuration for this call, then own the returned fd.
    let fd = unsafe { phux_blood_way_pipe(config.as_ptr(), std::ptr::null_mut()) };
    assert!(fd >= 0, "{}", crate::ffi::last_error());
    let mut ours = UnixStream::from_std(unsafe { Socket::from_raw_fd(fd) }).unwrap();
    let (mut peer, _) = server.accept().await.unwrap();
    assert_eq!(peer.read_u8().await.unwrap(), b'G');
    drop(peer);
    let mut line = String::new();
    ours.read_to_string(&mut line).await.unwrap();
    assert!(line.starts_with("lost ") || line.starts_with("refused "));
}

#[test]
fn it_needs_saved_trust_and_never_says_secrets() {
    let open = |config: &std::ffi::CStr| unsafe {
        phux_blood_way_pipe(config.as_ptr(), std::ptr::null_mut())
    };
    let bare = c"{\"endpoint\":\"quic://example.org:8788\",\"token\":\"secret\"}";
    assert_eq!(open(bare), -1);
    assert!(!crate::ffi::last_error().contains("secret"));
    let keyless =
        c"{\"endpoint\":\"quic://localhost:8788\",\"key_id\":\"phone\",\"chain_pem\":\"chain\"}";
    assert_eq!(open(keyless), -1);
    assert!(crate::ffi::last_error().contains("device key"));
}

#[tokio::test]
async fn its_first_line_says_why_there_is_no_way_and_no_secret() {
    let broke = WayError::Broke(io::Error::other("secret"));
    for (error, line) in [
        (
            WayError::Refused("secret".into()),
            "refused The server refused this phone. Pair it again.\n",
        ),
        (broke, "lost The connection failed.\n"),
    ] {
        let (mut ours, near) = UnixStream::pair().unwrap();
        run(near, async { Err(error) }, std::future::pending()).await;
        let mut said = String::new();
        ours.read_to_string(&mut said).await.unwrap();
        assert_eq!(said, line);
    }
}

/// Over QUIC both are the same silence.
#[tokio::test]
async fn a_stopped_server_is_told_from_a_computer_that_is_silent() {
    use phux_client_runtime::Target;
    // Nobody listens at a port that was just given back.
    let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = free.local_addr().unwrap();
    drop(free);
    let stopped = Target::quic(addr.to_string());
    // TEST-NET-1 is no computer.
    let mut asleep = Target::quic("192.0.2.1:8788");
    asleep.cert_fingerprint = Some("ab".repeat(32));
    for (target, line) in [
        (stopped, "lost The computer answers, but phux does not\n"),
        (asleep, "lost The connection failed.\n"),
    ] {
        let (mut ours, near) = UnixStream::pair().unwrap();
        let dial = Way::dial(&target, Duration::from_millis(200));
        run(near, dial, std::future::pending()).await;
        let mut said = String::new();
        ours.read_to_string(&mut said).await.unwrap();
        assert_eq!(said, line);
    }
}

#[tokio::test]
async fn an_end_that_is_closed_ends_a_dial() {
    let (ours, near) = UnixStream::pair().unwrap();
    drop(ours);
    tokio::time::timeout(
        LONG,
        run(near, std::future::pending(), std::future::pending()),
    )
    .await
    .unwrap();
}

#[tokio::test]
async fn frames_go_both_ways_in_order_and_an_end_goes_along() {
    let (mut ours, near) = UnixStream::pair().unwrap();
    let (far, mut server) = UnixStream::pair().unwrap();
    let talk = async {
        assert_eq!(ours.read_u8().await.unwrap(), b'\n');
        // Cut in the middle of a frame, as a socket may.
        ours.write_all(&ONE[..5]).await.unwrap();
        ours.write_all(&[&ONE[5..], TWO].concat()).await.unwrap();
        let mut got = [0; ONE.len() + TWO.len()];
        server.read_exact(&mut got).await.unwrap();
        assert_eq!(got.as_slice(), [ONE, TWO].concat());
        server.write_all(&[TWO, ONE].concat()).await.unwrap();
        drop(server);
        let mut got = Vec::new();
        ours.read_to_end(&mut got).await.unwrap();
        assert_eq!(got, [TWO, ONE].concat());
    };
    tokio::time::timeout(LONG, async {
        tokio::join!(
            run(near, async { Ok(Way::unix(far)) }, std::future::pending()),
            talk
        );
    })
    .await
    .unwrap();
}

/// What the app hears when the server hangs up, after it has said `before`.
async fn hung_up(before: &[u8], unheard: Option<Bytes>) -> Vec<u8> {
    let (mut ours, near) = UnixStream::pair().unwrap();
    let (far, mut server) = UnixStream::pair().unwrap();
    let talk = async {
        assert_eq!(ours.read_u8().await.unwrap(), b'\n');
        ours.write_all(ONE).await.unwrap();
        server.read_exact(&mut [0; ONE.len()]).await.unwrap();
        server.write_all(before).await.unwrap();
        drop(server);
        let mut got = Vec::new();
        ours.read_to_end(&mut got).await.unwrap();
        got
    };
    let run = run(near, async { Ok(Way::unix(far)) }, async { unheard });
    tokio::time::timeout(LONG, async { tokio::join!(run, talk).1 })
        .await
        .unwrap()
}

#[tokio::test]
async fn an_old_server_that_hangs_up_without_a_word_is_told_from_a_lost_one() {
    let refusal = || Some(Bytes::from_static(TWO));
    assert_eq!(hung_up(b"", refusal()).await, TWO);
    assert_eq!(hung_up(b"", None).await, b"");
    // One that has answered is not asked again.
    assert_eq!(hung_up(ONE, refusal()).await, ONE);
}

/// QUIC says no only after the stream is open, so the first line was empty.
#[tokio::test]
async fn a_pairing_that_quic_refuses_late_is_refused_and_not_lost() {
    use std::os::fd::FromRawFd;
    const UNAUTHORIZED: u32 = quictun::tunnel::AUTH_FAILED_CODE;
    const REFUSED: &[u8; 54] = b"refused The server refused this phone. Pair it again.\n";
    let dir = tempfile::tempdir().unwrap();
    let server = quictun::testing::quic_server(dir.path(), b"phux-quic/1");
    let config = std::ffi::CString::new(format!(
        r#"{{"endpoint":"quic://{}","token":"{}"}}"#,
        server.local_addr().unwrap(),
        "ab".repeat(32)
    ))
    .unwrap();
    // SAFETY: borrow the configuration for this call, then own the returned fd.
    let fd = unsafe { phux_blood_way_pipe(config.as_ptr(), std::ptr::null_mut()) };
    assert!(fd >= 0, "{}", crate::ffi::last_error());
    let mut ours = UnixStream::from_std(unsafe { Socket::from_raw_fd(fd) }).unwrap();
    let refuse = async {
        let peer = server.accept().await.unwrap().await.unwrap();
        let (_send, mut token) = peer.accept_bi().await.unwrap();
        token.read_exact(&mut [0; 4 + 32]).await.unwrap();
        assert_eq!(ours.read_u8().await.unwrap(), b'\n');
        ours.write_all(ONE).await.unwrap();
        peer.close(UNAUTHORIZED.into(), b"unauthorized");
        // Only the line: on Linux a socket that is closed with something unread ends in a reset.
        let mut said = [0; REFUSED.len()];
        ours.read_exact(&mut said).await.unwrap();
        said
    };
    let said = tokio::time::timeout(LONG, refuse).await.unwrap();
    assert_eq!(&said, REFUSED);
}
