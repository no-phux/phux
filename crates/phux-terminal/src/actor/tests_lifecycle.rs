//! Actor lifecycle tests: construction, seeded colors, ask markers,
//! PTY spawn/adopt, signals, pane kill, input/output interleaving,
//! history, and cancellation.

use super::test_support::*;
use super::*;

#[path = "tests_fixture_groups.rs"]
mod fixture_groups;
use fixture_groups::{FixtureGroup, FixturePane};

async fn snapshot_under_pty_pressure(refill_chunks: usize) {
    let bundle = TerminalActor::new(80, 24).expect("actor");
    let mut actor = bundle.actor;
    let (pty_tx, _writer) = actor.install_test_pty_channels();
    let mut output = bundle.handle.output.subscribe();
    for index in 0..200 {
        pty_tx
            .try_send(pressure_chunk(index))
            .expect("queued output");
    }
    let refill_tx = pty_tx.clone();
    let producer = tokio::task::spawn_local(async move {
        for index in 200..200 + refill_chunks {
            refill_tx
                .send(pressure_chunk(index))
                .await
                .expect("refill output");
        }
    });
    let (reply, replied) = oneshot::channel();
    bundle
        .handle
        .terminal()
        .expect("terminal")
        .snapshot
        .try_send(whole_snapshot(reply))
        .expect("snapshot request");
    let run = tokio::task::spawn_local(actor.run());
    let (_, base_seq) = tokio::time::timeout(ACTOR_EXIT_DEADLINE, replied)
        .await
        .expect("bounded reply")
        .expect("reply")
        .expect("snapshot");
    assert_eq!(
        base_seq, 1,
        "snapshot must precede the second ingress burst"
    );
    let mut bytes = Vec::new();
    let total_bytes = (200 + refill_chunks) * 1024;
    let mut expected_seq = 1;
    while bytes.len() < total_bytes {
        let next = tokio::time::timeout(ACTOR_EXIT_DEADLINE, output.recv())
            .await
            .expect("output deadline")
            .expect("output");
        if let ResourceOutput::Live {
            seq, bytes: chunk, ..
        } = next
        {
            assert_eq!(seq, expected_seq, "no output sequence gaps");
            expected_seq += 1;
            bytes.extend_from_slice(&chunk);
        }
    }
    let expected: Vec<_> = (0..200 + refill_chunks).flat_map(pressure_bytes).collect();
    assert_eq!(
        bytes, expected,
        "service preserves ordered, distinguishable PTY chunks"
    );
    producer.await.expect("producer finished");
    bundle.token.cancel();
    run.await.expect("actor stopped");
}

fn pressure_chunk(index: usize) -> PtyEvent {
    PtyEvent::Bytes {
        chunk: Bytes::from(pressure_bytes(index)),
        read_at: std::time::Instant::now(),
    }
}

fn pressure_bytes(index: usize) -> Vec<u8> {
    let marker = format!("chunk-{index:08x} ");
    let mut bytes = vec![b'x'; 1024];
    bytes[..marker.len()].copy_from_slice(marker.as_bytes());
    bytes
}

/// Test-only hangup ceiling for the flush fixtures (a deadline, so idle
/// traps still return on the first poll).
const CONTENDED_FLUSH_GRACE: std::time::Duration = std::time::Duration::from_millis(2500);

/// More than the reader channel plus kernel buffer can absorb, derived from
/// the production constants (`PTY_READ_BATCH` bytes per queued slot).
const TERMINAL_FLUSH_BYTES: usize =
    super::spawn::PTY_CHANNEL_DEPTH * super::spawn::PTY_READ_BATCH + 512 * 1024;

/// Poll until `path` exists or 30 s pass (shell scheduling, not the flush).
async fn wait_until_fixture_exists(path: &std::path::Path) -> bool {
    tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while !path.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .is_ok()
}

/// Poll the SIGHUP flush marker until it lands or the grace expires.
async fn wait_for_flush_marker(path: &std::path::Path) -> String {
    let started = tokio::time::Instant::now();
    loop {
        let body = std::fs::read_to_string(path).unwrap_or_default();
        if body.contains("flushed")
            || started.elapsed() >= CONTENDED_FLUSH_GRACE + std::time::Duration::from_millis(500)
        {
            return body;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
}

/// Ask the actor behind `handle` for its process handoff.
async fn request_upgrade(
    handle: &ResourceHandle,
    wants: phux_terminal_api::handoff::Wants,
) -> phux_terminal_api::handoff::ProcessHandoff {
    let (reply, rx) = oneshot::channel();
    handle
        .terminal()
        .expect("terminal facet")
        .upgrade
        .send(UpgradeHandleRequest { wants, reply })
        .await
        .expect("send upgrade request");
    rx.await.expect("upgrade reply")
}

#[path = "tests_lifecycle_construction.rs"]
mod construction;

#[path = "tests_lifecycle_pty.rs"]
mod pty;

#[path = "tests_lifecycle_leave.rs"]
pub(super) mod leave;

#[path = "tests_lifecycle_termination.rs"]
mod termination;

#[path = "tests_lifecycle_history.rs"]
mod history;

#[path = "tests_snapshot_images.rs"]
mod snapshot_images;
