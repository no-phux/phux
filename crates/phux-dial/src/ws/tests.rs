//! WebSocket transport, address parsing and liveness regressions.

use std::time::Duration;

use super::*;

mod phases;

#[test]
fn parses_ws_and_wss_targets() {
    let ws = WsTarget::parse("ws://127.0.0.1:8787/path").expect("ws");
    assert_eq!(
        (ws.host.as_str(), ws.port, ws.secure),
        ("127.0.0.1", 8787, false)
    );
    assert!(ws.is_loopback());

    let wss = WsTarget::parse("wss://example.com/phux").expect("wss");
    assert_eq!(
        (wss.host.as_str(), wss.port, wss.secure),
        ("example.com", 443, true)
    );
    assert!(!wss.is_loopback());

    assert!(WsTarget::parse("https://example.com/").is_err());
}

#[test]
fn parses_ipv6_loopback_targets() {
    for scheme in ["ws", "wss"] {
        let target =
            WsTarget::parse(&format!("{scheme}://[::1]:8787/phux")).expect("IPv6 WebSocket target");
        assert_eq!(target.host, "[::1]");
        assert_eq!(target.server_name, "::1");
        assert_eq!(target.port, 8787);
        assert!(target.is_loopback());
    }
}

fn plain_dial(url: String) -> WsDial {
    WsDial {
        url,
        token: None,
        trust: CertTrust::SkipVerify,
        tls_server_name: None,
        identity: None,
    }
}

#[tokio::test]
async fn refused_tcp_connect_classifies_unreachable() {
    // Bind then drop a listener so the port is known-refusing.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = listener.local_addr().expect("local addr").port();
    drop(listener);

    let err = dial(&plain_dial(format!("ws://127.0.0.1:{port}")))
        .await
        .expect_err("nothing is listening");
    assert!(matches!(err, DialError::Unreachable(_)), "got {err:?}");
    assert!(
        err.to_string()
            .starts_with("transport connect error: dial 127.0.0.1:"),
        "got {err}"
    );
}

/// `.invalid` (RFC 2606) never resolves: the `MagicDNS`-down shape.
#[tokio::test]
async fn unresolvable_hostname_classifies_unreachable() {
    let err = dial(&plain_dial(
        "ws://phux-test-nxdomain.invalid:8787".to_owned(),
    ))
    .await
    .expect_err(".invalid never resolves");
    assert!(matches!(err, DialError::Unreachable(_)), "got {err:?}");
    assert!(
        err.to_string().contains("name resolution failed"),
        "got {err}"
    );
}

#[tokio::test]
async fn explicit_no_identity_dials_pinned_ipv6_wss_with_bearer_auth() {
    const TOKEN: &str = "11111111111111111111111111111111";
    let dir = tempfile::tempdir().expect("tempdir");
    let tls = crate::testing::server_tls(dir.path(), None);
    let fingerprint =
        crate::cert::cert_fingerprint(&dir.path().join("cert.pem")).expect("certificate pin");
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(tls));
    let listener = tokio::net::TcpListener::bind("[::1]:0")
        .await
        .expect("bind WSS fixture");
    let port = listener.local_addr().expect("fixture address").port();

    let server = async move {
        let (tcp, _) = listener.accept().await.expect("accept TCP");
        let tls = acceptor.accept(tcp).await.expect("accept TLS");
        #[allow(
            clippy::result_large_err,
            reason = "tokio-tungstenite fixes the HTTP rejection response type for its handshake callback"
        )]
        let mut ws = tokio_tungstenite::accept_hdr_async(
            tls,
            |request: &tokio_tungstenite::tungstenite::handshake::server::Request, response| {
                assert_eq!(
                    request.headers().get("host").expect("IPv6 Host authority"),
                    format!("[::1]:{port}").as_str()
                );
                assert_eq!(
                    request
                        .headers()
                        .get("authorization")
                        .expect("bearer header")
                        .to_str()
                        .expect("ASCII bearer header"),
                    format!("Bearer {TOKEN}")
                );
                Ok(response)
            },
        )
        .await
        .expect("upgrade WebSocket");
        assert_eq!(
            ws.next()
                .await
                .expect("binary message")
                .expect("read message"),
            Message::Binary(b"pinned-wss".to_vec().into())
        );
    };
    let client = async {
        let mut ws = dial_with_identity(
            &WsDial {
                url: format!("wss://[::1]:{port}"),
                token: Some(TOKEN.to_owned()),
                trust: CertTrust::Pinned(fingerprint),
                tls_server_name: None,
                identity: Some(TlsClientIdentity::PemFiles {
                    certificate: dir.path().join("unused-missing-cert"),
                    private_key: dir.path().join("unused-missing-key"),
                }),
            },
            &TlsClientIdentity::None,
        )
        .await
        .expect("explicit pinned WSS dial");
        ws.send(Message::Binary(b"pinned-wss".to_vec().into()))
            .await
            .expect("send payload");
    };

    tokio::join!(server, client);
}

/// Compressed test timings: the production 10s/30s shape, 100x faster.
const TEST_PING: Duration = Duration::from_millis(100);
const TEST_DEAD: Duration = Duration::from_millis(300);

/// Silence walks the state machine: quiet -> ping -> quiet while waiting
/// for the answer -> dead once the whole window elapses.
#[test]
fn silence_pings_then_declares_the_peer_dead() {
    let start = Instant::now();
    let mut keepalive = WsKeepalive::with_timings(start, TEST_PING, TEST_DEAD);

    assert_eq!(keepalive.poll(start), WsLiveness::Idle(TEST_PING));
    assert_eq!(keepalive.poll(start + TEST_PING), WsLiveness::Ping);

    keepalive.note_ping(start + TEST_PING);
    assert_eq!(
        keepalive.poll(start + TEST_PING),
        WsLiveness::Idle(TEST_PING)
    );
    assert_eq!(keepalive.poll(start + TEST_PING * 2), WsLiveness::Ping);

    keepalive.note_ping(start + TEST_PING * 2);
    assert_eq!(keepalive.poll(start + TEST_DEAD), WsLiveness::Dead);
}

/// A process without a turn for longer than the window has not asked yet, and
/// a ping that it sends late gets as long for its answer as any other.
#[test]
fn a_peer_is_asked_and_may_answer_before_it_is_dead() {
    let start = Instant::now();
    let mut keepalive = WsKeepalive::with_timings(start, TEST_PING, TEST_DEAD);
    let late = start + TEST_DEAD * 2;
    assert_eq!(keepalive.poll(late), WsLiveness::Ping);
    keepalive.note_ping(late);
    assert_eq!(keepalive.poll(late), WsLiveness::Idle(TEST_PING));
    assert_eq!(keepalive.poll(late + TEST_PING), WsLiveness::Dead);
}

/// Any inbound message rearms the whole policy: the death deadline moves
/// and the ping schedule restarts.
#[test]
fn inbound_traffic_rearms_after_a_ping() {
    let start = Instant::now();
    let mut keepalive = WsKeepalive::with_timings(start, TEST_PING, TEST_DEAD);
    keepalive.note_ping(start + TEST_PING);

    let pong = start + TEST_PING + Duration::from_millis(10);
    keepalive.note_inbound(pong);

    assert_eq!(keepalive.poll(pong), WsLiveness::Idle(TEST_PING));
    assert_eq!(
        keepalive.poll(pong + TEST_DEAD - Duration::from_millis(1)),
        WsLiveness::Ping
    );
    keepalive.note_ping(pong + TEST_DEAD - TEST_PING);
    assert_eq!(keepalive.poll(pong + TEST_DEAD), WsLiveness::Dead);
}

/// A connection in memory, for a test whose clock stands still while anybody
/// has work. A `responsive` peer keeps reading (so tungstenite answers
/// pings); otherwise it holds the stream open and never polls it: the far end
/// of a half-open TCP connection.
async fn connect_halves(responsive: bool) -> (WsReader, WsWriter) {
    let (here, there) = tokio::io::duplex(4096);
    tokio::spawn(async move {
        let mut ws = tokio_tungstenite::accept_async(there)
            .await
            .expect("ws upgrade");
        if responsive {
            while ws.next().await.is_some() {}
        } else {
            std::future::pending::<()>().await;
        }
    });
    let ws = upgrade(
        &plain_dial("ws://peer.test".to_owned()),
        Box::new(here),
        &|_| {},
    )
    .await
    .expect("upgrade");
    let (tx, rx) = ws.split();
    let keepalive = WsKeepalive::with_timings(Instant::now(), TEST_PING, TEST_DEAD);
    (WsReader { rx, keepalive }, WsWriter { tx })
}

/// The next data frame, skipping control frames.
async fn recv_message_alive(
    reader: &mut WsReader,
    writer: &mut WsWriter,
) -> Result<Option<Vec<u8>>, DialError> {
    loop {
        match recv_activity_alive(reader, writer).await? {
            WsActivity::Message(data) => return Ok(Some(data)),
            WsActivity::Control => {}
            WsActivity::Closed => return Ok(None),
        }
    }
}

/// A stalled peer is reported as `Stalled` within the liveness window
/// instead of hanging, which is what puts a network-switched laptop on
/// the reconnect path.
#[tokio::test(start_paused = true)]
async fn keepalive_reports_a_stalled_peer_instead_of_hanging() {
    let (mut reader, mut writer) = connect_halves(false).await;
    let opened = Instant::now();

    let err = tokio::time::timeout(TEST_DEAD * 10, recv_message_alive(&mut reader, &mut writer))
        .await
        .expect("the keepalive must bound the read")
        .expect_err("a silent peer is not a clean close");

    assert!(matches!(err, DialError::Stalled(_)), "got {err:?}");
    assert!(
        err.to_string().starts_with("transport stalled: "),
        "got {err}"
    );
    assert!(
        opened.elapsed() >= TEST_DEAD,
        "must not condemn a peer before its window elapses: {:?}",
        opened.elapsed()
    );
}

/// A connection that is full takes no ping either.
#[tokio::test(start_paused = true)]
async fn a_peer_that_reads_nothing_is_stalled_too() {
    let (mut reader, mut writer) = connect_halves(false).await;
    let is_sent = writer.send(&[0; 64 * 1024]).now_or_never().is_some();
    assert!(!is_sent, "the connection is full");

    let said = tokio::time::timeout(TEST_DEAD * 10, recv_message_alive(&mut reader, &mut writer));
    let said = said.await.expect("the keepalive must bound the ping");
    assert!(matches!(said, Err(DialError::Stalled(_))), "got {said:?}");
}

/// No false positives: a quiet peer that answers pings stays up across
/// many liveness windows.
#[tokio::test(start_paused = true)]
async fn a_quiet_but_healthy_peer_is_never_declared_dead() {
    let (mut reader, mut writer) = connect_halves(true).await;

    let outcome =
        tokio::time::timeout(TEST_DEAD * 8, recv_message_alive(&mut reader, &mut writer)).await;
    assert!(
        outcome.is_err(),
        "a quiet healthy connection stays open; got {outcome:?}"
    );
}

/// The answer came while this process had no turn.
#[tokio::test(start_paused = true)]
async fn an_answer_that_lies_in_the_socket_counts() {
    let (mut reader, mut writer) = connect_halves(true).await;
    reader.keepalive.note_ping(Instant::now());
    writer.send_ping().await.expect("ping");
    tokio::time::advance(TEST_DEAD * 2).await;

    let activity = recv_activity_alive(&mut reader, &mut writer).await;
    assert_eq!(activity.expect("alive"), WsActivity::Control);
}

/// A caller-owned probe sees the pong through the activity-aware API.
#[tokio::test(start_paused = true)]
async fn activity_receive_surfaces_a_probe_pong() {
    let (mut reader, mut writer) = connect_halves(true).await;

    writer.send_ping().await.expect("probe ping");
    let activity = tokio::time::timeout(TEST_DEAD, recv_activity_alive(&mut reader, &mut writer))
        .await
        .expect("responsive peer answers before the probe deadline")
        .expect("probe receive");

    assert_eq!(activity, WsActivity::Control);
}
