use std::io;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};
use std::time::Duration;

use futures_util::FutureExt as _;
use phux_protocol::wire::frame::FrameKind;
use tokio::io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, ReadBuf};

use super::super::super::{Shared, Wake, lock};
use super::super::duplex::MAX_EXTRA_INBOUND_BATCHES;
use super::super::{ConnectOptions, Pump};
use super::{WriteFixture, written_frames};
use crate::connection::io::Io;
use crate::control::encode;

macro_rules! start_pump {
    ($running:ident, $fixture:ident, $wake:ident) => {
        let mut pump = Pump::new(
            "duplex",
            &mut $fixture.io,
            ConnectOptions::default(),
            &$fixture.shared,
            &mut $fixture.signals,
            &$wake,
        );
        let $running = pump.run();
        tokio::pin!($running);
        assert!($running.as_mut().now_or_never().is_none());
    };
}

fn counting_wake() -> (Wake, Arc<AtomicUsize>) {
    let count = Arc::new(AtomicUsize::new(0));
    let wake_count = Arc::clone(&count);
    let wake: Wake = Arc::new(move || {
        wake_count.fetch_add(1, Ordering::SeqCst);
    });
    (wake, count)
}

fn queue_pings(shared: &Shared, nonces: impl IntoIterator<Item = u64>) {
    let mut control = lock(shared);
    for nonce in nonces {
        control.queue_frame(&FrameKind::Ping { nonce });
    }
}

#[tokio::test]
async fn inbound_wakes_while_outbound_stream_write_is_blocked() -> io::Result<()> {
    let mut fixture = WriteFixture::new(1024);
    let shared = Arc::clone(&fixture.shared);
    let outbound = Arc::clone(&fixture.signals.outbound);
    let (wake, wakes) = counting_wake();
    start_pump!(running, fixture, wake);

    queue_pings(&shared, 0..1024);
    outbound.notify_one();
    assert!(running.as_mut().now_or_never().is_none());
    assert!(!lock(&shared).has_outbound(), "flush took the batch");

    let before = wakes.load(Ordering::SeqCst);
    fixture
        .peer
        .write_all(&encode(&FrameKind::Ping { nonce: 77 }))
        .await?;
    assert!(running.as_mut().now_or_never().is_none());
    assert_eq!(
        wakes.load(Ordering::SeqCst),
        before + 1,
        "inbound applied while the write waits"
    );
    assert!(
        lock(&shared).has_outbound(),
        "reply waits for a followup flush"
    );
    Ok(())
}

#[tokio::test]
async fn incoming_pong_settles_probe_while_stream_write_is_blocked() -> io::Result<()> {
    let mut fixture = WriteFixture::new(4096);
    let shared = Arc::clone(&fixture.shared);
    let outbound = Arc::clone(&fixture.signals.outbound);
    let (wake, _wakes) = counting_wake();
    start_pump!(running, fixture, wake);
    drop(written_frames(&mut fixture.peer));

    fixture.rebind.send_modify(|n| *n += 1);
    assert!(running.as_mut().now_or_never().is_none());
    let nonce = written_frames(&mut fixture.peer)
        .find_map(|frame| match FrameKind::decode(&frame) {
            Ok((FrameKind::Ping { nonce }, [])) => Some(nonce),
            _ => None,
        })
        .ok_or_else(|| io::Error::other("rebind sent no probe"))?;
    assert_eq!(lock(&shared).round_trip(), None);

    queue_pings(&shared, 0..2048);
    outbound.notify_one();
    assert!(running.as_mut().now_or_never().is_none());
    fixture
        .peer
        .write_all(&encode(&FrameKind::Pong { nonce }))
        .await?;
    assert!(running.as_mut().now_or_never().is_none());
    assert!(
        lock(&shared).round_trip().is_some(),
        "incoming pong settled the outstanding probe during the blocked write"
    );
    Ok(())
}

#[tokio::test]
async fn repeated_nudge_does_not_rearm_a_probe_answered_during_backpressure() -> io::Result<()> {
    let mut fixture = WriteFixture::new(1024);
    let (wake, wakes) = counting_wake();
    let mut pump = Pump::new(
        "duplex",
        &mut fixture.io,
        ConnectOptions::default(),
        &fixture.shared,
        &mut fixture.signals,
        &wake,
    );
    assert!(pump.start_probe().await.is_ok());
    let nonce = pump.probe_nonce;
    drop(written_frames(&mut fixture.peer));
    queue_pings(&fixture.shared, 100..400);
    {
        let repeat = pump.start_probe();
        tokio::pin!(repeat);
        assert!(repeat.as_mut().now_or_never().is_none());
        fixture
            .peer
            .write_all(&encode(&FrameKind::Pong { nonce }))
            .await?;
        assert!(repeat.as_mut().now_or_never().is_none());
        assert_eq!(wakes.load(Ordering::SeqCst), 1);
        assert!(lock(&fixture.shared).round_trip().is_some());
        let mut sink = tokio::io::sink();
        tokio::select! {
            result = &mut repeat => assert!(result.is_ok()),
            _ = tokio::io::copy(&mut fixture.peer, &mut sink) => panic!("stream closed"),
            () = tokio::time::sleep(Duration::from_secs(2)) => panic!("probe did not drain"),
        }
    }
    assert!(pump.probe_deadline.is_none());
    Ok(())
}

#[tokio::test]
async fn interleaved_inbound_keeps_pinned_stream_batch_intact() -> io::Result<()> {
    let mut fixture = WriteFixture::new(1024);
    let shared = Arc::clone(&fixture.shared);
    let outbound = Arc::clone(&fixture.signals.outbound);
    let (wake, _wakes) = counting_wake();
    start_pump!(running, fixture, wake);
    drop(written_frames(&mut fixture.peer));

    let nonces: Vec<u64> = (0..300).collect();
    queue_pings(&shared, nonces.iter().copied());
    outbound.notify_one();
    assert!(running.as_mut().now_or_never().is_none());
    let mut expected = Vec::new();
    for nonce in &nonces {
        expected.extend_from_slice(&encode(&FrameKind::Ping { nonce: *nonce }));
    }

    fixture
        .peer
        .write_all(&encode(&FrameKind::Ping { nonce: 9999 }))
        .await?;
    assert!(
        running.as_mut().now_or_never().is_none(),
        "inbound progress must not cancel the pending batch"
    );
    expected.extend_from_slice(&encode(&FrameKind::Pong { nonce: 9999 }));

    let mut got = Vec::new();
    let mut buf = [0u8; 512];
    let collect = async {
        while got.len() < expected.len() {
            let read = fixture.peer.read(&mut buf).await?;
            assert!(read > 0, "pump closed early");
            got.extend_from_slice(&buf[..read]);
            let end = running.as_mut().now_or_never();
            assert!(end.is_none(), "pump stayed live while draining: {end:?}");
        }
        Ok::<_, io::Error>(())
    };
    tokio::time::timeout(Duration::from_secs(2), collect).await??;
    assert_eq!(got, expected, "every byte written once, in order");
    Ok(())
}

struct FloodReader {
    enabled: Arc<AtomicBool>,
    batches: Arc<AtomicUsize>,
    frame: Vec<u8>,
}

impl AsyncRead for FloodReader {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if !self.enabled.load(Ordering::SeqCst) {
            return Poll::Pending;
        }
        assert!(self.frame.len() <= buf.remaining());
        buf.put_slice(&self.frame);
        self.batches.fetch_add(1, Ordering::SeqCst);
        Poll::Ready(Ok(()))
    }
}

struct GatedWriter {
    blocked: Arc<AtomicBool>,
    output: Arc<Mutex<Vec<u8>>>,
}

impl AsyncWrite for GatedWriter {
    fn poll_write(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.blocked.load(Ordering::SeqCst) {
            return Poll::Pending;
        }
        self.output
            .lock()
            .map_err(|_| io::Error::other("output poisoned"))?
            .extend_from_slice(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn blocked_stream_write_reads_bounded_batches_then_flushes_replies() -> io::Result<()> {
    let mut fixture = WriteFixture::new(1);
    let blocked = Arc::new(AtomicBool::new(false));
    let output = Arc::new(Mutex::new(Vec::new()));
    let enabled = Arc::new(AtomicBool::new(false));
    let reads = Arc::new(AtomicUsize::new(0));
    fixture.io = Io::stream(
        Box::new(FloodReader {
            enabled: Arc::clone(&enabled),
            batches: Arc::clone(&reads),
            frame: encode(&FrameKind::Ping { nonce: 42 }),
        }),
        Box::new(GatedWriter {
            blocked: Arc::clone(&blocked),
            output: Arc::clone(&output),
        }),
    );
    let shared = Arc::clone(&fixture.shared);
    let outbound = Arc::clone(&fixture.signals.outbound);
    let (wake, wakes) = counting_wake();
    start_pump!(running, fixture, wake);

    let output_bytes = || {
        output
            .lock()
            .map_err(|_| io::Error::other("output poisoned"))
    };
    output_bytes()?.clear();
    blocked.store(true, Ordering::SeqCst);
    queue_pings(&shared, [100, 101, 102]);
    outbound.notify_one();
    assert!(running.as_mut().now_or_never().is_none());
    enabled.store(true, Ordering::SeqCst);
    assert!(running.as_mut().now_or_never().is_none());
    assert_eq!(wakes.load(Ordering::SeqCst), MAX_EXTRA_INBOUND_BATCHES);
    assert_eq!(reads.load(Ordering::SeqCst), MAX_EXTRA_INBOUND_BATCHES);
    assert!(
        lock(&shared).has_outbound(),
        "replies queued behind the pending write"
    );

    enabled.store(false, Ordering::SeqCst);
    blocked.store(false, Ordering::SeqCst);
    let end = running.as_mut().now_or_never();
    assert!(end.is_none(), "pump stayed live: {end:?}");
    let mut expected = Vec::new();
    for nonce in [100, 101, 102] {
        expected.extend(encode(&FrameKind::Ping { nonce }));
    }
    expected.extend(encode(&FrameKind::Pong { nonce: 42 }).repeat(MAX_EXTRA_INBOUND_BATCHES));
    assert_eq!(*output_bytes()?, expected);
    Ok(())
}
