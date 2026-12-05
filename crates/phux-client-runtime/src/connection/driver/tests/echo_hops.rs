//! Exercise the real process-global hop sink without changing the test runner's environment.

#[cfg(feature = "engine")]
use phux_protocol::ResourceId;
#[cfg(feature = "engine")]
use phux_protocol::caps::ServerCapabilities;
#[cfg(feature = "engine")]
use phux_wire_fixtures::{HelloOk, bootstrap_frames, output};
use std::path::Path;
#[cfg(feature = "engine")]
use std::sync::atomic::{AtomicUsize, Ordering};

use super::*;

fn isolated(name: &str, body: impl FnOnce(&Path)) {
    const CHILD: &str = "PHUX_TEST_RECEIPT_HOPS";
    if let Some(path) = std::env::var_os(CHILD) {
        body(Path::new(&path));
        return;
    }
    let directory = tempfile::tempdir().expect("private hop directory");
    let path = directory.path().join("hops.tsv");
    let result = std::process::Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", name, "--nocapture", "--test-threads=1"])
        .env(CHILD, &path)
        .env("PHUX_ECHO_HOPS", &path)
        .output()
        .expect("hop child");
    let stdout = String::from_utf8_lossy(&result.stdout);
    assert!(
        result.status.success() && stdout.contains("test result: ok. 1 passed;"),
        "{name}:\n{stdout}{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn receipts(path: &Path) -> usize {
    std::fs::read_to_string(path)
        .unwrap_or_default()
        .lines()
        .filter(|line| {
            let fields: Vec<_> = line.split('\t').collect();
            assert_eq!(fields.len(), 3);
            assert_eq!(fields[0], std::process::id().to_string());
            assert!(fields[2].parse::<u128>().expect("timestamp") > 0);
            fields[1] == "client_recv"
        })
        .count()
}

#[cfg(feature = "engine")]
fn seed(fixture: &WriteFixture) -> (ResourceId, Arc<crate::publication::Publication>) {
    let terminal = ResourceId::local(1);
    {
        let mut plane = lock(&fixture.shared);
        plane.connection_opened();
        let _ = plane.take_outbound();
        plane
            .feed(HelloOk::new(b"incarnation".to_vec(), ServerCapabilities::new()).build())
            .expect("hello");
    }
    for frame in bootstrap_frames(&terminal, [1, 1], [20, 4], b"before") {
        frames::feed_unlocked(&fixture.shared, frame).expect("bootstrap");
    }
    let mut plane = lock(&fixture.shared);
    let _ = plane.take_outbound();
    (terminal, Arc::clone(plane.publication()))
}

#[cfg(feature = "engine")]
#[test]
fn receipt_is_recorded_before_the_owner_can_publish() {
    isolated(
        "connection::driver::tests::echo_hops::receipt_is_recorded_before_the_owner_can_publish",
        |path| {
            let mut fixture = WriteFixture::new(64 * 1024);
            let (terminal, publication) = seed(&fixture);
            // Keep the plane alive after the worker drops its IO fixture;
            // retiring the plane correctly removes its publications.
            let shared = Arc::clone(&fixture.shared);
            assert_eq!(
                publication
                    .acquire(&terminal)
                    .expect("initial publication")
                    .last_seq,
                0
            );
            let engine = lock(&shared).engine().expect("engine").clone();
            let (entered, resume) = engine.pause_next_apply_for_test().expect("owner gate");
            let inbound = Bytes::from(encode(&output(&terminal, 1, b"after")));
            let worker = std::thread::spawn(move || {
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .expect("runtime");
                runtime.block_on(async {
                    let wake: Wake = Arc::new(|| {});
                    Pump::new(
                        "receipt-before-apply",
                        &mut fixture.io,
                        ConnectOptions::default(),
                        &fixture.shared,
                        &mut fixture.signals,
                        &wake,
                    )
                    .accept_inbound(Ok(Some(vec![inbound])))
                    .await
                })
            });
            entered
                .recv_timeout(Duration::from_secs(5))
                .expect("owner entered");
            // Capture before releasing the production owner gate, but always
            // release it before asserting so a regression cannot strand a thread.
            let count = receipts(path);
            let before = publication.acquire(&terminal).expect("old publication");
            resume.send(()).expect("release owner");
            worker
                .join()
                .expect("pump thread")
                .expect("output accepted");
            assert_eq!(before.last_seq, 0);
            assert_eq!(count, 1, "receipt must precede even the start of apply");
            assert_eq!(
                publication
                    .acquire(&terminal)
                    .expect("new publication")
                    .last_seq,
                1
            );
            assert_eq!(receipts(path), 1);
            drop(shared);
        },
    );
}

#[cfg(feature = "engine")]
#[test]
fn receipt_survives_blocked_post_apply_writes_and_coalesced_wakes() {
    isolated(
        "connection::driver::tests::echo_hops::receipt_survives_blocked_post_apply_writes_and_coalesced_wakes",
        |path| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(async {
                    tokio::time::timeout(Duration::from_secs(5), blocked_write(path))
                        .await
                        .expect("blocked-write regression must finish");
                });
        },
    );
}

#[cfg(feature = "engine")]
struct Calls(AtomicUsize);

#[cfg(feature = "engine")]
impl crate::Listener for Calls {
    fn on_activity(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[cfg(feature = "engine")]
async fn blocked_write(path: &Path) {
    let mut fixture = WriteFixture::new(1024);
    let (terminal, publication) = seed(&fixture);
    assert_eq!(
        publication
            .acquire(&terminal)
            .expect("initial publication")
            .last_seq,
        0
    );
    let calls = Arc::new(Calls(AtomicUsize::new(0)));
    let client = crate::Runtime::embedded(ControlOptions::default());
    client.set_listener(calls.clone());
    // Installation itself wakes. Drain it so this test begins without a
    // pending notification, then leave the next wake pending across two reads.
    let _ = client.take_events();
    let baseline = calls.0.load(Ordering::SeqCst);
    // Use the runtime's actual edge-trigger, not a test copy of coalescing.
    let wake: Wake = Arc::new(move || client.wake());
    let mut pump = Pump::new(
        "blocked-receipt",
        &mut fixture.io,
        ConnectOptions::default(),
        &fixture.shared,
        &mut fixture.signals,
        &wake,
    );
    let mut written = Vec::new();
    {
        let mut plane = lock(&fixture.shared);
        for nonce in 0..1024 {
            let ping = FrameKind::Ping { nonce };
            written.extend(encode(&ping));
            plane.queue_frame(&ping);
        }
    }
    {
        let accepting = pump.accept_inbound(Ok(Some(vec![Bytes::from(encode(&output(
            &terminal, 1, b"after",
        )))])));
        tokio::pin!(accepting);
        assert!(
            accepting.as_mut().now_or_never().is_none(),
            "write is blocked"
        );
        let frame = publication
            .acquire(&terminal)
            .expect("published while writing");
        assert_eq!(frame.last_seq, 1);
        assert!(frame.text().contains("after"));
        assert_eq!(receipts(path), 1, "receipt exists before the callback");
        assert_eq!(calls.0.load(Ordering::SeqCst), baseline);
        let mut received = vec![0; written.len()];
        let (accepted, drained) = tokio::join!(accepting, fixture.peer.read_exact(&mut received));
        accepted.expect("output accepted after write");
        drained.expect("drain writer");
        assert_eq!(received, written, "the queued outbound batch is unchanged");
    }
    let _ = written_frames(&mut fixture.peer).count();
    assert_eq!(calls.0.load(Ordering::SeqCst), baseline + 1);
    for seq in [2, 3] {
        let batch = [FrameKind::Ping { nonce: seq }, output(&terminal, seq, b".")]
            .map(|frame| Bytes::from(encode(&frame)))
            .to_vec();
        pump.accept_inbound(Ok(Some(batch)))
            .await
            .expect("subsequent multi-frame batch");
        assert_eq!(
            publication.acquire(&terminal).expect("published").last_seq,
            seq
        );
        assert_eq!(
            receipts(path),
            usize::try_from(seq).expect("small sequence")
        );
        assert_eq!(
            calls.0.load(Ordering::SeqCst),
            baseline + 1,
            "wake coalesced"
        );
    }
    pump.accept_inbound(Ok(Some(vec![Bytes::from(encode(&FrameKind::Ping {
        nonce: 9,
    }))])))
    .await
    .expect("control-only batch");
    assert_eq!(receipts(path), 4, "receipt is not terminal-output evidence");
    assert_eq!(
        publication
            .acquire(&terminal)
            .expect("same publication")
            .last_seq,
        3,
        "a control-only batch creates no terminal publication"
    );
    assert_eq!(calls.0.load(Ordering::SeqCst), baseline + 1);
}

#[test]
fn empty_eof_and_failed_reads_do_not_claim_receipt() {
    isolated(
        "connection::driver::tests::echo_hops::empty_eof_and_failed_reads_do_not_claim_receipt",
        |path| {
            tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime")
                .block_on(async {
                    let mut fixture = WriteFixture::new(1024);
                    let wake: Wake = Arc::new(|| {});
                    let mut pump = Pump::new(
                        "empty-receipt",
                        &mut fixture.io,
                        ConnectOptions::default(),
                        &fixture.shared,
                        &mut fixture.signals,
                        &wake,
                    );
                    for frames in [vec![], vec![Bytes::new(), Bytes::new()]] {
                        pump.accept_inbound(Ok(Some(frames)))
                            .await
                            .expect("empty read");
                    }
                    assert!(pump.accept_inbound(Ok(None)).await.is_err());
                    assert!(
                        pump.accept_inbound(Err(LinkError::Read(
                            std::io::ErrorKind::BrokenPipe.into()
                        )))
                        .await
                        .is_err()
                    );
                    assert_eq!(receipts(path), 0);
                    // A real control-only batch is still transport receipt, not
                    // evidence that terminal output or a new sequence was received.
                    pump.accept_inbound(Ok(Some(vec![Bytes::from(encode(&FrameKind::Ping {
                        nonce: 9,
                    }))])))
                    .await
                    .expect("ping");
                    assert_eq!(receipts(path), 1);
                });
        },
    );
}
