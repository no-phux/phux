//! Test-only [`TerminalActor`] methods and helpers shared by the
//! sibling test modules.

use super::*;

impl TerminalActor {
    /// The actor's current shared adaptive tick interval.
    #[cfg(test)]
    pub fn adaptive_tick_interval_for_test(&self) -> std::time::Duration {
        self.adaptive_tick_interval()
    }

    /// Drive `on_frame_ack`; `true` if it produced an RTT sample.
    #[cfg(test)]
    pub fn on_frame_ack_for_test(&mut self, client_id: ClientId, seq: u64) -> bool {
        self.on_frame_ack(client_id, seq)
    }

    /// Force tick emission for every consumer.
    #[cfg(test)]
    pub const fn enable_tick_emit_for_test(&mut self) {
        self.publication.force_tick = true;
    }

    /// Turn tick emission for every consumer off.
    #[cfg(test)]
    pub const fn disable_tick_emit_for_test(&mut self) {
        self.publication.force_tick = false;
    }

    /// Write `bytes` and mark the tick dirty, like the PTY path (a direct
    /// `vt_write` would be skipped by the idle short-circuit).
    #[cfg(test)]
    pub fn vt_write_for_test(&mut self, bytes: &[u8]) {
        self.terminal.borrow_mut().vt_write(bytes);
        self.publish_input_snapshot();
        self.terminal_dirty_since_tick = true;
        self.agent_dirty_since_detect = true;
        if let Some(keep) = &mut self.keep {
            keep.touch(std::time::Instant::now());
        }
        self.owe_packing();
    }

    /// Test-only: run one state-sync tick exactly as the `run` loop's tick
    /// arm would, without driving real time.
    #[cfg(test)]
    pub(crate) fn service_state_tick_for_test(&mut self) {
        self.service_state_tick();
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

/// A grid resize that resyncs clients and keeps the last cell size.
pub(super) const fn grid_resize(cols: u16, rows: u16) -> ResizeRequest {
    ResizeRequest {
        cols,
        rows,
        cell_px: None,
        resync_clients: true,
        resync_only: false,
        resync_for: None,
    }
}

/// Deliver `request` to the actor's resize mailbox.
pub(super) async fn resize(handle: &ResourceHandle, request: ResizeRequest) {
    let terminal = handle.terminal().expect("terminal facet");
    terminal.resize.send(request).await.expect("send resize");
}

/// Poll granularity for drain loops, which run until
/// [`ACTOR_EXIT_DEADLINE`].
pub(super) const DRAIN_POLL_TICK: std::time::Duration = std::time::Duration::from_millis(100);

/// An outbound mailbox pair shaped like `AttachedClient::tx`; hold the
/// receiver so sends do not see a closed channel.
pub(super) fn dummy_outbound() -> (mpsc::Sender<Outbound>, mpsc::Receiver<Outbound>) {
    mpsc::channel(16)
}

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

/// A native bootstrap of terminal 1, stream 1, bootstrap 1 for `owner`,
/// under default limits and the production capture bounds.
pub(super) fn native_bootstrap(
    owner: u64,
    reply: oneshot::Sender<
        Result<NativeBootstrapReply, phux_terminal_api::native_state::NativeStateError>,
    >,
) -> NativeBootstrapRequest {
    NativeBootstrapRequest::full_budget(
        owner,
        phux_protocol::ids::ResourceId::local(1),
        phux_protocol::ids::StreamId::new(1).expect("stream id"),
        phux_protocol::ids::BootstrapId::new(1).expect("bootstrap id"),
        phux_protocol::caps::BootstrapLimits::default(),
        reply,
    )
}

/// A fresh, unpublished history binding of terminal 1, bootstrap 1 on
/// `stream_id`, holding `cursor`.
pub(super) fn cursor_owner(
    cursor: crate::native_state::OpaqueHistoryCursor,
    stream_id: phux_protocol::ids::StreamId,
) -> NativeCursorOwner {
    NativeCursorOwner {
        cancellation: tokio_util::sync::CancellationToken::new(),
        history_released: false,
        superseded: false,
        cursor,
        record_index: 0,
        touched: tokio::time::Instant::now(),
        next_page_seq: 1,
        terminal_id: phux_protocol::ids::ResourceId::local(1),
        stream_id,
        bootstrap_id: phux_protocol::ids::BootstrapId::new(1).expect("bootstrap id"),
    }
}

/// The widest bootstrap bounds a client may negotiate.
pub(super) fn wide_bootstrap_limits() -> phux_protocol::caps::BootstrapLimits {
    phux_protocol::caps::BootstrapLimits::new(
        phux_protocol::MAX_BOOTSTRAP_CHUNK_BYTES,
        phux_protocol::DEFAULT_HISTORY_PAGE_BYTES,
    )
    .expect("wide negotiated bootstrap bound")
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
