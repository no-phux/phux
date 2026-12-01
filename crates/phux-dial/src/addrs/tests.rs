use std::sync::Mutex;
use std::time::Duration;

use super::*;

fn addr(text: &str) -> SocketAddr {
    text.parse().expect("socket address")
}

#[test]
fn alternates_keep_the_first_addresss_class_once() {
    let resolved = Resolved::from_addrs([
        addr("[::1]:4433"),
        addr("127.0.0.1:4433"),
        addr("10.0.0.5:4433"),
        addr("127.0.0.1:4433"),
        addr("[::1]:4433"),
    ])
    .expect("addresses");
    assert_eq!(resolved.addr, addr("[::1]:4433"));
    assert_eq!(resolved.alternates, vec![addr("127.0.0.1:4433")]);

    let routable = Resolved::from_addrs([
        addr("[2001:db8::1]:443"),
        addr("[::1]:443"),
        addr("192.0.2.7:443"),
    ])
    .expect("addresses");
    assert_eq!(routable.alternates, vec![addr("192.0.2.7:443")]);
    assert_eq!(Resolved::from_addrs([]), None);
}

#[tokio::test]
async fn an_ip_literal_resolves_to_itself() {
    let resolved = lookup("[::1]", 7).await.expect("literal");
    assert_eq!(resolved.addr, addr("[::1]:7"));
    assert!(resolved.alternates.is_empty());
}

#[test]
fn attempts_alternate_families_starting_with_the_first() {
    let order = attempt_order(
        addr("[::1]:1"),
        &[
            addr("[::2]:1"),
            addr("127.0.0.1:1"),
            addr("127.0.0.2:1"),
            addr("127.0.0.3:1"),
        ],
    );
    assert_eq!(
        order,
        vec![
            addr("[::1]:1"),
            addr("127.0.0.1:1"),
            addr("[::2]:1"),
            addr("127.0.0.2:1"),
            addr("127.0.0.3:1"),
        ]
    );
    assert_eq!(
        attempt_order(addr("127.0.0.1:1"), &[]),
        vec![addr("127.0.0.1:1")]
    );
}

/// The macOS `*.localhost` shape: the first address never answers, the
/// second does, and the dial completes one attempt delay later rather than
/// after the first attempt's timeout.
#[tokio::test(start_paused = true)]
async fn a_silent_first_address_falls_through_to_the_next() {
    let silent = addr("[::1]:4433");
    let live = addr("127.0.0.1:4433");
    let started = tokio::time::Instant::now();
    let won = race(vec![silent, live], ATTEMPT_DELAY, |target| async move {
        if target == silent {
            std::future::pending::<()>().await;
        }
        Ok::<_, DialError>(target)
    })
    .await
    .expect("the live address");
    assert_eq!(won, live);
    assert_eq!(started.elapsed(), ATTEMPT_DELAY);
}

#[tokio::test(start_paused = true)]
async fn a_failed_attempt_starts_the_next_at_once() {
    let refused = addr("[::1]:4433");
    let live = addr("127.0.0.1:4433");
    let started = tokio::time::Instant::now();
    let won = race(
        vec![refused, live],
        Duration::from_secs(60),
        |target| async move {
            if target == refused {
                return Err(DialError::Unreachable("refused".to_owned()));
            }
            Ok(target)
        },
    )
    .await
    .expect("the live address");
    assert_eq!(won, live);
    assert_eq!(started.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn a_prompt_first_address_is_the_only_attempt() {
    let tried = Mutex::new(Vec::new());
    let first = addr("127.0.0.1:1");
    let won = race(vec![first, addr("127.0.0.2:1")], ATTEMPT_DELAY, |target| {
        tried.lock().expect("lock").push(target);
        async move { Ok::<_, DialError>(target) }
    })
    .await
    .expect("first");
    assert_eq!(won, first);
    assert_eq!(*tried.lock().expect("lock"), vec![first]);
}

#[tokio::test(start_paused = true)]
async fn when_all_fail_an_answer_beats_silence() {
    let silent = addr("[::1]:1");
    let refusing = addr("127.0.0.1:1");
    let err = race(vec![silent, refusing], ATTEMPT_DELAY, |target| async move {
        if target == silent {
            return Err::<(), _>(DialError::Unreachable("timed out".to_owned()));
        }
        Err(DialError::AuthRefused("unauthorized".to_owned()))
    })
    .await
    .expect_err("both fail");
    assert!(matches!(err, DialError::AuthRefused(_)), "got {err:?}");
}

/// Real QUIC: a bound UDP socket that never answers (Lima's forward
/// missing on `::1`) as the first address, a live listener second.
#[tokio::test]
async fn a_quic_dial_reaches_the_listener_behind_a_silent_address() {
    let dir = tempfile::tempdir().expect("tempdir");
    let endpoint = crate::testing::quic_server(dir.path(), phux_protocol::policy::QUIC_ALPN);
    let live = endpoint.local_addr().expect("local");
    let server = tokio::spawn(async move {
        let conn = endpoint
            .accept()
            .await
            .expect("incoming")
            .await
            .expect("handshake");
        conn.closed().await;
    });
    let black_hole = std::net::UdpSocket::bind("127.0.0.1:0").expect("bind");
    let silent = black_hole.local_addr().expect("local");

    let dial = crate::QuicDial {
        addr: silent,
        alternates: vec![live],
        server_name: "localhost".to_owned(),
        token: None,
        trust: crate::CertTrust::SkipVerify,
        identity: None,
        inner: None,
    };
    let (_endpoint, conn) = tokio::time::timeout(
        Duration::from_secs(5),
        crate::quic::connect_with_alpn(&dial, phux_protocol::policy::QUIC_ALPN),
    )
    .await
    .expect("well inside the handshake timeout")
    .expect("handshake through the second address");
    assert_eq!(conn.remote_address(), live);
    conn.close(0_u32.into(), b"done");
    server.await.expect("server");
}
