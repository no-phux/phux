//! Test-only [`TerminalActor`] methods and helpers shared by the
//! sibling test modules.

use super::*;

impl TerminalActor {
    /// Write `bytes` like the PTY path.
    #[cfg(test)]
    pub fn vt_write_for_test(&mut self, bytes: &[u8]) {
        self.changing().vt_write(bytes);
        self.publish_input_snapshot();
        self.agent_dirty_since_detect = true;
        if let Some(keep) = &mut self.keep {
            keep.touch(std::time::Instant::now());
        }
        self.owe_packing();
    }
}

/// Ceiling on joins of actors already told to stop. Not a performance
/// bound: it only turns a real hang into a failure, generously enough to
/// survive a saturated machine.
pub(super) const ACTOR_EXIT_DEADLINE: std::time::Duration = std::time::Duration::from_secs(30);

/// Run a future on a fresh `LocalSet`, where the `!Send` actor can be
/// spawned. A macro, so large test futures stay inline rather than moved.
macro_rules! on_local {
    ($body:expr) => {
        tokio::task::LocalSet::new().run_until(Box::pin($body))
    };
}
pub(super) use on_local;

/// Cancel an actor and join its task, failing on a hang or a panic.
pub(super) async fn stop(token: &CancellationToken, join: tokio::task::JoinHandle<()>) {
    token.cancel();
    tokio::time::timeout(ACTOR_EXIT_DEADLINE, join)
        .await
        .expect("actor did not exit after cancel")
        .expect("actor task panicked");
}

/// A grid resize that keeps the last cell size.
pub(super) const fn grid_resize(cols: u16, rows: u16) -> ResizeRequest {
    ResizeRequest {
        cols,
        rows,
        cell_px: None,
    }
}

/// Deliver `request` to the actor's resize mailbox.
pub(super) fn resize(handle: &ResourceHandle, request: ResizeRequest) {
    let terminal = handle.terminal().expect("terminal facet");
    terminal.resize.try_send(request).expect("send resize");
}

/// Poll granularity for drain loops, which run until
/// [`ACTOR_EXIT_DEADLINE`].
pub(super) const DRAIN_POLL_TICK: std::time::Duration = std::time::Duration::from_millis(100);

/// A viewport snapshot with every image protocol and no byte or frame
/// bound, chunked one byte at a time.
pub(super) fn whole_snapshot(
    reply: oneshot::Sender<Result<(SnapshotBytes, u64), phux_terminal_api::grid::CaptureError>>,
) -> SnapshotRequest {
    SnapshotRequest {
        image_protocols: phux_protocol::caps::ImageProtocolSet::all(),
        scrollback: None,
        max_bytes: usize::MAX,
        max_frames: usize::MAX,
        chunk_bytes: 1,
        reply,
    }
}

/// The viewport as right-trimmed rows, skipping wide-cell tails.
pub(super) fn render_viewport(t: &GhosttyTerminal<'_>) -> Vec<String> {
    let mut synth = SnapshotSynthesizer::new().expect("synthesizer");
    synth.screen_state(t, 0).expect("screen_state").lines
}

/// Naive subsequence search for test assertions on VT byte streams.
pub(super) fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

/// Scrollback bounds that set only the line count (bytes stay default).
#[cfg(test)]
pub(super) const fn test_scrollback(lines: u32) -> phux_config_core::limits::ScrollbackLimits {
    phux_config_core::limits::ScrollbackLimits::new(
        lines,
        phux_config_core::limits::DEFAULT_HISTORY_BYTES,
    )
}
