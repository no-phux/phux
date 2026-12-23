//! Resize and resync tests: terminal/PTY winsize propagation,
//! XTWINOPS size queries, debounced resync broadcasts, and resize
//! storm behavior.

use super::test_support::*;
use super::*;

/// Collect output until a resync has re-sent the snapshot preamble and
/// `marker`, or the deadline passes. Returns the last resync's grid and
/// every byte seen.
async fn await_resync_with(
    out: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
    marker: &[u8],
) -> (Option<(u16, u16)>, Vec<u8>) {
    let mut acc: Vec<u8> = Vec::new();
    let mut dims = None;
    let deadline = tokio::time::Instant::now() + ACTOR_EXIT_DEADLINE;
    while tokio::time::Instant::now() < deadline {
        match tokio::time::timeout(DRAIN_POLL_TICK, out.recv()).await {
            Ok(Ok(ResourceOutput::Resync {
                cols, rows, bytes, ..
            })) => {
                dims = Some((cols, rows));
                acc.extend_from_slice(&bytes);
                if contains_subslice(&acc, b"\x1b[!p") && contains_subslice(&acc, marker) {
                    break;
                }
            }
            Ok(Ok(ResourceOutput::Live { bytes, .. })) => acc.extend_from_slice(&bytes),
            Ok(Ok(ResourceOutput::Control { .. })) => {}
            Ok(Err(_)) => break,
            Err(_) => tokio::task::yield_now().await,
        }
    }
    (dims, acc)
}

/// A resync re-sent the DECSTR snapshot preamble and the grid's `marker`.
fn assert_resync_bytes(acc: &[u8], marker: &[u8]) {
    let text = String::from_utf8_lossy(acc);
    assert!(
        contains_subslice(acc, b"\x1b[!p"),
        "no DECSTR preamble: {text:?}"
    );
    assert!(
        contains_subslice(acc, marker),
        "grid content not re-sent: {text:?}"
    );
}

type SharedMaster = std::sync::Arc<std::sync::Mutex<Box<dyn portable_pty::MasterPty + Send>>>;

/// The kernel winsize: `(cols, rows, pixel_width, pixel_height)`.
fn winsize(master: &SharedMaster) -> (u16, u16, u16, u16) {
    let got = master
        .lock()
        .expect("master lock")
        .get_size()
        .expect("size");
    (got.cols, got.rows, got.pixel_width, got.pixel_height)
}

/// Poll the kernel winsize until it reaches `want` (the resize mailbox is
/// async), failing after a bounded wait.
async fn wait_for_winsize(master: &SharedMaster, want: (u16, u16, u16, u16)) {
    for _ in 0..200 {
        if winsize(master) == want {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    }
    panic!(
        "winsize never reached {want:?}; kernel reports {:?}",
        winsize(master)
    );
}

/// Advance paused time past the resync debounce, yielding first so the
/// actor has armed it.
async fn settle_past_resync_debounce() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(RESIZE_RESYNC_DEBOUNCE * 4).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

fn drain_resync_dims(
    out: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
) -> Vec<(u16, u16)> {
    drain_resyncs(out)
        .into_iter()
        .map(|(cols, rows, _, _)| (cols, rows))
        .collect()
}

/// Collect queued replacements in order, skipping live output and lag drops.
fn drain_resyncs(
    out: &mut tokio::sync::broadcast::Receiver<ResourceOutput>,
) -> Vec<(u16, u16, ResyncReason, ResyncAudience)> {
    let mut resyncs = Vec::new();
    loop {
        match out.try_recv() {
            Ok(ResourceOutput::Resync {
                cols,
                rows,
                reason,
                audience,
                ..
            }) => resyncs.push((cols, rows, reason, audience)),
            Ok(ResourceOutput::Live { .. } | ResourceOutput::Control { .. })
            | Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => {}
            Err(_) => break,
        }
    }
    resyncs
}

mod geometry;
mod order;
mod pty_geometry;
mod resync;
mod storms;
