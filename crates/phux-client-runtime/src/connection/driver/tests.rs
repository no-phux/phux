use std::sync::{Arc, Mutex};

use bytes::BytesMut;
use futures_util::FutureExt;
use phux_protocol::wire::frame::{FrameKind, TYPE_PING};
use phux_protocol::wire::framing::LENGTH_PREFIX_LEN;
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::sync::{Notify, watch};

use super::*;
use crate::connection::io::SEND_BUDGET;
use crate::control::{ControlOptions, ControlPlane, encode};

mod diagnostics;
mod duplex;
mod wss_diagnostics;

#[test]
fn wsl_reconnects_like_a_local_upgrade_without_overriding_custom_pacing() {
    let target = Target::wsl("/linux.sock".into(), "/custom/phux".into());
    assert_eq!(
        options_for(&target, ConnectOptions::default()).ladder,
        crate::reconnect::Ladder::LOCAL_UPGRADE
    );
    let custom = crate::reconnect::Ladder::flat(Duration::from_secs(2));
    let options = ConnectOptions {
        ladder: custom,
        ..ConnectOptions::default()
    };
    assert_eq!(options_for(&target, options).ladder, custom);
}

struct WriteFixture {
    io: Io,
    // Keep the unread peer alive so the writer waits instead of failing.
    peer: tokio::io::DuplexStream,
    shared: Shared,
    signals: Signals,
    close: watch::Sender<bool>,
    nudge: watch::Sender<u64>,
    resync: watch::Sender<u64>,
    rebind: watch::Sender<u64>,
}

impl WriteFixture {
    fn new(capacity: usize) -> Self {
        let (stream, peer) = tokio::io::duplex(capacity);
        let (reader, writer) = tokio::io::split(stream);
        let (close, close_rx) = watch::channel(false);
        let (nudge, nudge_rx) = watch::channel(0);
        let (resync, resync_rx) = watch::channel(0);
        let (rebind, rebind_rx) = watch::channel(0);
        Self {
            io: Io::stream(Box::new(reader), Box::new(writer)),
            peer,
            shared: Arc::new(Mutex::new(ControlPlane::new(
                std::time::Instant::now(),
                ControlOptions::default(),
            ))),
            signals: Signals {
                trace: Arc::new(Mutex::new(None)),
                outbound: Arc::new(Notify::new()),
                resync: resync_rx,
                nudge: nudge_rx,
                rebind: rebind_rx,
                close: close_rx,
            },
            close,
            nudge,
            resync,
            rebind,
        }
    }
}

/// Start a pump on `fixture`'s socket as `$name`, polled once so it has
/// written its opening, and bind the pinned run future to `$running`.
macro_rules! start_pump {
    ($running:ident, $fixture:ident, $name:literal) => {
        let wake: Wake = Arc::new(|| {});
        let mut pump = Pump::new(
            $name,
            &mut $fixture.io,
            ConnectOptions::default(),
            &$fixture.shared,
            &mut $fixture.signals,
            &wake,
        );
        let $running = pump.run();
        tokio::pin!($running);
        assert!($running.as_mut().now_or_never().is_none());
    };
}

/// The complete frames written to `peer` so far, without waiting.
fn written_frames(peer: &mut tokio::io::DuplexStream) -> impl Iterator<Item = BytesMut> {
    let mut written = BytesMut::with_capacity(4096);
    while let Some(Ok(read)) = peer.read_buf(&mut written).now_or_never() {
        if read == 0 {
            break;
        }
    }
    std::iter::from_fn(move || phux_protocol::wire::framing::split_frame(&mut written).unwrap())
}

/// Between dials, a fresh path or recovery request should redial as soon
/// as it arrives, independently of how much of the backoff remains.
#[tokio::test(start_paused = true)]
async fn redial_signals_interrupt_backoff_at_any_age() {
    for backoff_ms in [17, 1_000, 60_000] {
        for age_ms in [0, 1, backoff_ms / 2, backoff_ms - 1] {
            for event in [Redial::Nudge, Redial::Resync, Redial::Rebind] {
                check_redial(
                    Duration::from_millis(backoff_ms),
                    Duration::from_millis(age_ms),
                    event,
                )
                .await;
            }
        }
    }
}

#[derive(Debug)]
enum Redial {
    Nudge,
    Resync,
    Rebind,
}

async fn check_redial(backoff: Duration, age: Duration, event: Redial) {
    let mut fixture = WriteFixture::new(1024);
    let sender = match event {
        Redial::Nudge => &fixture.nudge,
        Redial::Resync => &fixture.resync,
        Redial::Rebind => &fixture.rebind,
    };
    let wake: Wake = Arc::new(|| {});
    let waiting = wait_to_retry(backoff, &fixture.shared, &mut fixture.signals, &wake);
    tokio::pin!(waiting);
    assert!(waiting.as_mut().now_or_never().is_none());
    tokio::time::advance(age).await;
    assert!(
        waiting.as_mut().now_or_never().is_none(),
        "an unsignaled backoff of {backoff:?} finished after {age:?}"
    );

    // Poll instead of awaiting: with time paused Tokio would auto-advance
    // an awaited timer, hiding a signal that failed to interrupt it.
    sender.send_modify(|n| *n += 1);
    assert_eq!(
        waiting.as_mut().now_or_never(),
        Some(false),
        "{event:?} after {age:?} should cut a {backoff:?} backoff short"
    );
}

/// A refused token ends even an attached window; a lost link redials.
#[test]
fn only_a_refused_token_ends_the_session_from_the_link() {
    let refused = LinkError::Closed(DialError::AuthRefused("unauthorized".to_owned()));
    match link_end("mini", &refused) {
        ConnectionEnd::Refused(message) => assert!(message.contains("re-pair"), "{message}"),
        other => panic!("a refused token is final, got {other:?}"),
    }
    let closed = LinkError::Closed(DialError::Connect("closed by peer".to_owned()));
    assert!(matches!(
        link_end("mini", &closed),
        ConnectionEnd::Dropped(Some(_))
    ));
    let lost = LinkError::Read(std::io::ErrorKind::ConnectionReset.into());
    assert!(matches!(
        link_end("mini", &lost),
        ConnectionEnd::Dropped(Some(_))
    ));
    // No redial gets past ssh refusing the host key.
    let host_key = LinkError::Read(std::io::Error::other(
        "stdio bridge closed (exit status: 255): Host key verification failed.",
    ));
    assert!(matches!(
        link_end("mini", &host_key),
        ConnectionEnd::Refused(_)
    ));
    // Nor a refused key, or an agent whose touch nobody gave: a redial
    // would only prompt again.
    for refused in [
        "stdio bridge closed (exit status: 255): me@box: Permission denied (publickey).",
        "stdio bridge closed (exit status: 255): sign_and_send_pubkey: signing failed for \
         ED25519-SK \"me@mac\" from agent: agent refused operation",
    ] {
        let lane = LinkError::Read(std::io::Error::other(refused));
        assert!(
            matches!(link_end("mini", &lane), ConnectionEnd::Refused(_)),
            "{refused}"
        );
    }
}

/// A sign-in that needs a person stops even an attached session, so it
/// waits for Retry with no further attempts; a dropped link with a working
/// key redials on its own.
#[tokio::test(start_paused = true)]
async fn a_refused_sign_in_waits_for_retry_and_a_drop_redials() {
    let shared = diagnostics::inventory_attempt(AttemptTrace::connection(), true).await;
    assert!(lock(&shared).attached_once());
    let dropped = link_end(
        "mini",
        &LinkError::Read(std::io::ErrorKind::ConnectionReset.into()),
    );
    assert!(matches!(
        finish_attempt(&shared, dropped, 9, 1),
        Decision::RetryBackoff
    ));
    let refused = crate::connection::establish::DialFailure::Ssh(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "the ssh sign-in to box was cancelled or refused; connect again to retry\n\
         me@box: Permission denied (publickey).",
    ))
    .end("mini");
    assert!(matches!(
        finish_attempt(&shared, refused, 10, 1),
        Decision::Stop
    ));
    assert_eq!(lock(&shared).status(), Status::Failed);
    let refused = lock(&shared)
        .last_error()
        .is_some_and(crate::connection::ssh_needs_person);
    assert!(refused, "Retry is offered for this refusal");
}

#[tokio::test]
async fn close_interrupts_a_blocked_opening_write() {
    // One byte of capacity cannot hold HELLO. Polling once gets the
    // opening write stuck, without sleeps or a real socket's buffers.
    let mut fixture = WriteFixture::new(1);
    start_pump!(running, fixture, "blocked-hello");
    assert_eq!(lock(&fixture.shared).connection_epoch(), 1);
    fixture.close.send(true).expect("driver receives close");
    let end = tokio::time::timeout(Duration::from_secs(1), running)
        .await
        .expect("close must interrupt the blocked HELLO");
    assert!(matches!(end, ConnectionEnd::Closed));
}

#[tokio::test]
async fn close_interrupts_a_blocked_outbound_flush() {
    // HELLO fits, then a batch of pings fills the unread peer's buffer.
    let mut fixture = WriteFixture::new(1024);
    let outbound = Arc::clone(&fixture.signals.outbound);
    start_pump!(running, fixture, "blocked-flush");
    {
        let mut control = lock(&fixture.shared);
        for nonce in 0..1024 {
            control.queue_frame(&FrameKind::Ping { nonce });
        }
    }
    outbound.notify_one();
    assert!(running.as_mut().now_or_never().is_none());
    assert!(
        !lock(&fixture.shared).has_outbound(),
        "flush took the batch"
    );
    fixture.close.send(true).expect("driver receives close");
    let end = tokio::time::timeout(Duration::from_secs(1), running)
        .await
        .expect("close must interrupt a selected outbound write");
    assert!(matches!(end, ConnectionEnd::Closed));
}

fn blocked_pump<'a>(fixture: &'a mut WriteFixture, wake: &'a Wake) -> Pump<'a> {
    Pump::new(
        "blocked-reply",
        &mut fixture.io,
        ConnectOptions::default(),
        &fixture.shared,
        &mut fixture.signals,
        wake,
    )
}

#[tokio::test]
async fn inbound_batch_wakes_before_blocked_flush() {
    let mut fixture = WriteFixture::new(1);
    let shared = Arc::clone(&fixture.shared);
    let (tx, rx) = std::sync::mpsc::channel();
    let wake: Wake = Arc::new(move || {
        assert!(shared.try_lock().is_ok());
        assert!(tx.send(()).is_ok());
    });
    let mut pump = blocked_pump(&mut fixture, &wake);
    let pings = (1..=2)
        .map(|nonce| encode(&FrameKind::Ping { nonce }).into())
        .collect();
    let accepting = pump.accept_inbound(Ok(Some(pings)));
    tokio::pin!(accepting);
    assert!(accepting.as_mut().now_or_never().is_none());
    assert_eq!(rx.try_iter().count(), 1, "one wake for both pending PONGs");
}

#[tokio::test]
async fn input_expiry_wakes_before_blocked_flush() {
    let mut fixture = WriteFixture::new(1);
    let shared = Arc::clone(&fixture.shared);
    {
        let mut control = lock(&shared);
        control.apply_paste(&phux_protocol::ids::ResourceId::local(1), "pending");
        let Some(deadline) = control.next_operation_deadline() else {
            panic!("a pending paste has a deadline")
        };
        control.observe_time(deadline);
        control.queue_frame(&FrameKind::Ping { nonce: 1 });
    }
    let (tx, rx) = std::sync::mpsc::channel();
    let wake: Wake = Arc::new(move || {
        let Ok(control) = shared.try_lock() else {
            panic!("the wake runs with the control unlocked")
        };
        assert!(control.next_operation_deadline().is_none());
        assert!(tx.send(()).is_ok());
    });
    let mut pump = blocked_pump(&mut fixture, &wake);
    let expiring = pump.expire_inputs();
    tokio::pin!(expiring);
    assert!(expiring.as_mut().now_or_never().is_none());
    assert_eq!(rx.try_iter().count(), 1, "expiry visible while PING waits");
}

#[tokio::test(start_paused = true)]
async fn a_send_that_makes_no_progress_drops_the_link() {
    let mut fixture = WriteFixture::new(1);
    start_pump!(running, fixture, "stalled-send");
    tokio::time::advance(SEND_BUDGET).await;
    let end = running
        .as_mut()
        .now_or_never()
        .expect("a shut window must end the attempt");
    match end {
        ConnectionEnd::Dropped(Some(message)) if message == "send stalled" => {}
        other => panic!("a shut window must drop the attempt, got {other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn a_quiet_attached_session_probes() {
    let mut fixture = WriteFixture::new(64 * 1024);
    let outbound = Arc::clone(&fixture.signals.outbound);
    start_pump!(running, fixture, "quiet");
    lock(&fixture.shared).set_status_for_test(Status::Attached);
    outbound.notify_one();
    assert!(running.as_mut().now_or_never().is_none());
    tokio::time::advance(QUIET_PROBE).await;
    assert!(running.as_mut().now_or_never().is_none());

    let types: Vec<_> = written_frames(&mut fixture.peer)
        .map(|frame| frame[LENGTH_PREFIX_LEN])
        .collect();
    assert!(
        types.contains(&TYPE_PING),
        "a quiet attached session must probe; wrote {types:?}"
    );
}

/// An answered probe publishes its round trip: off QUIC, the time since the
/// probe went out. A new connection forgets the last one.
#[tokio::test(start_paused = true)]
async fn an_answered_probe_publishes_its_round_trip() {
    let mut fixture = WriteFixture::new(64 * 1024);
    start_pump!(running, fixture, "round-trip");
    fixture.rebind.send_modify(|n| *n += 1);
    assert!(running.as_mut().now_or_never().is_none());
    assert_eq!(lock(&fixture.shared).round_trip(), None);

    tokio::time::advance(Duration::from_millis(40)).await;
    let mut peer = fixture.peer;
    peer.write_all(&encode(&FrameKind::Pong { nonce: 1 }))
        .await
        .unwrap();
    assert!(running.as_mut().now_or_never().is_none());
    assert_eq!(
        lock(&fixture.shared).round_trip(),
        Some(Duration::from_millis(40))
    );
    lock(&fixture.shared).connection_opened();
    assert_eq!(lock(&fixture.shared).round_trip(), None);
}

#[tokio::test(start_paused = true)]
async fn websocket_control_activity_cannot_confirm_typed_frames() {
    check_unrelated_reply(Bytes::new()).await;
}

#[tokio::test(start_paused = true)]
async fn a_delayed_first_pong_cannot_confirm_the_next_probe() {
    check_unrelated_reply(encode(&FrameKind::Pong { nonce: 1 }).into()).await;
}

async fn check_unrelated_reply(unrelated: Bytes) {
    let mut fixture = WriteFixture::new(64 * 1024);
    let wake: Wake = Arc::new(|| {});
    let mut pump = Pump::new(
        "probe",
        &mut fixture.io,
        ConnectOptions::default(),
        &fixture.shared,
        &mut fixture.signals,
        &wake,
    );
    assert!(pump.start_probe().await.is_ok());
    // A second nudge can produce two replies to the first probe.
    assert!(pump.start_probe().await.is_ok());
    pump.settle_probe(&[encode(&FrameKind::Pong { nonce: 1 }).into()]);
    assert!(pump.probe_deadline.is_none());
    assert!(pump.start_probe().await.is_ok());
    pump.settle_probe(&[unrelated]);
    assert!(pump.probe_deadline.is_some());
    pump.settle_probe(&[encode(&FrameKind::Pong { nonce: 2 }).into()]);
    assert!(pump.probe_deadline.is_none());
}

/// A backlog of stale traffic can keep a probe pending, even past its
/// original deadline, but only the matching PONG proves stream liveness.
#[tokio::test(start_paused = true)]
async fn stale_probe_traffic_extends_the_deadline_without_answering() {
    use StaleFrame::{Ping, WrongPong};

    let timeout = ConnectOptions::default().probe_timeout;
    let tick = Duration::from_millis(1);
    let before_deadline = timeout.checked_sub(tick).unwrap();
    // Enumerate every ordering of up to three non-answering frames.
    for length in 0..=3 {
        for pattern in 0..(1 << length) {
            let backlog: Vec<_> = (0..length)
                .map(|index| match (pattern >> index) & 1 {
                    0 => Ping,
                    _ => WrongPong,
                })
                .collect();
            for gap in [tick, timeout / 2, before_deadline] {
                check_probe(timeout, gap, &backlog, false).await;
                check_probe(timeout, gap, &backlog, true).await;
            }
        }
    }
}

#[derive(Debug)]
enum StaleFrame {
    Ping,
    WrongPong,
}

async fn check_probe(timeout: Duration, gap: Duration, backlog: &[StaleFrame], answer: bool) {
    let mut fixture = WriteFixture::new(64 * 1024);
    start_pump!(running, fixture, "stale");
    lock(&fixture.shared).set_status_for_test(Status::Attached);
    fixture.rebind.send_modify(|n| *n += 1);
    assert!(running.as_mut().now_or_never().is_none());
    let sent = Instant::now();
    let nonce = written_frames(&mut fixture.peer)
        .find_map(|frame| match FrameKind::decode(&frame) {
            Ok((FrameKind::Ping { nonce }, [])) => Some(nonce),
            _ => None,
        })
        .expect("the rebind sends a probe");
    let case = format!("{backlog:?}, gap={gap:?}, answer={answer}");

    for stale in backlog {
        tokio::time::advance(gap).await;
        let frame = match stale {
            StaleFrame::Ping => FrameKind::Ping { nonce },
            StaleFrame::WrongPong => FrameKind::Pong { nonce: nonce ^ 1 },
        };
        fixture.peer.write_all(&encode(&frame)).await.unwrap();
        assert!(running.as_mut().now_or_never().is_none(), "{case}");
        assert_eq!(
            lock(&fixture.shared).round_trip(),
            None,
            "{stale:?} should not publish RTT: {case}"
        );
    }

    let tick = Duration::from_millis(1);
    // Let Tokio process due timers before checking the pump at the boundary.
    tokio::time::sleep(timeout.checked_sub(tick).unwrap()).await;
    assert!(
        running.as_mut().now_or_never().is_none(),
        "probe should wait until a full timeout after the last frame: {case}"
    );

    if answer {
        // Put a matching PONG behind a non-answer in one inbound batch.
        let mut bytes = encode(&FrameKind::Pong { nonce: nonce ^ 1 });
        bytes.extend(encode(&FrameKind::Pong { nonce }));
        fixture.peer.write_all(&bytes).await.unwrap();
        assert!(running.as_mut().now_or_never().is_none(), "{case}");
        assert_eq!(
            lock(&fixture.shared).round_trip(),
            Some(sent.elapsed()),
            "RTT begins when the probe was sent: {case}"
        );
        tokio::time::sleep(timeout).await;
        assert!(
            running.as_mut().now_or_never().is_none(),
            "the matching PONG should disarm the probe: {case}"
        );
    } else {
        tokio::time::sleep(tick).await;
        match running.as_mut().now_or_never() {
            Some(ConnectionEnd::Dropped(Some(message)))
                if message == "liveness probe timed out" => {}
            other => panic!("expected liveness timeout, got {other:?}: {case}"),
        }
    }
}
