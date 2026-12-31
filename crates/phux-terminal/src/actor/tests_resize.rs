//! Sizes: how they reach the grid and the PTY, what a program is told of them,
//! and that everyone who looks draws anew once they have settled.

use super::test_support::*;
use super::*;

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

/// Advance paused time until the sizes have settled, yielding first so the
/// actor has them.
async fn settle() {
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
    tokio::time::advance(RESIZE_SETTLES * 4).await;
    for _ in 0..8 {
        tokio::task::yield_now().await;
    }
}

/// How often everyone was told to draw anew since the last look.
fn told(out: &mut tokio::sync::broadcast::Receiver<ResourceOutput>) -> usize {
    std::iter::from_fn(|| out.try_recv().ok())
        .filter(|output| matches!(output, ResourceOutput::Resized))
        .count()
}

/// The size of the grid, by the actor's own picture.
async fn grid(handle: &ResourceHandle) -> Result<(u16, u16), Box<dyn std::error::Error>> {
    let (reply, picture) = oneshot::channel();
    handle
        .terminal()?
        .snapshot
        .send(whole_snapshot(reply))
        .await?;
    let (picture, _) = picture.await??;
    Ok((picture.cols, picture.rows))
}

mod geometry;
mod order;
mod pty_geometry;
mod queued_output;
mod settles;
