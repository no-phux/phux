//! Wake a text wait on pane output instead of the next poll.
//!
//! A side connection subscribes to the Terminal's `dirty`/`idle` events: the
//! first output of a burst wakes the loop at once, and inside a burst it
//! polls at [`BURST_POLL_INTERVAL`], since `dirty` fires once per burst.
//! Best-effort: if the subscription fails (an old or stalled server), the
//! loop keeps its plain poll gap.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::{AgentEvent, FrameKind};
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use super::MatchScope;
use crate::attach::connection::Connection;

/// Poll gap while the pane is streaming a viewport-only read.
const BURST_POLL_INTERVAL: Duration = Duration::from_millis(10);

/// Poll gap while streaming a read that carries history, which can be
/// thousands of rows per read.
const BURST_HISTORY_POLL_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Default)]
struct WakeState {
    /// Signalled on `dirty` and `idle`; a signal with no waiter is kept.
    notify: Notify,
    /// Between a `dirty` and its `idle`.
    in_burst: AtomicBool,
}

/// The side subscription, cancelled when dropped.
pub(super) struct OutputWake {
    state: Arc<WakeState>,
    task: JoinHandle<()>,
    burst_interval: Duration,
}

impl OutputWake {
    pub(super) fn spawn(socket: &Path, terminal: ResourceId, scope: &MatchScope) -> Self {
        let state = Arc::new(WakeState::default());
        let task = tokio::spawn(follow(socket.to_path_buf(), terminal, Arc::clone(&state)));
        let burst_interval = if scope.history_request().is_some() {
            BURST_HISTORY_POLL_INTERVAL
        } else {
            BURST_POLL_INTERVAL
        };
        Self {
            state,
            task,
            burst_interval,
        }
    }

    /// Wait until the next read is due: output starting or ending, or the
    /// poll gap, which shrinks while the pane is streaming (`changed` is
    /// whether the last read differed from the one before).
    pub(super) async fn pause(&self, interval: Duration, changed: bool) {
        let gap = if changed || self.state.in_burst.load(Ordering::Relaxed) {
            self.burst_interval.min(interval)
        } else {
            interval
        };
        tokio::select! {
            () = tokio::time::sleep(gap) => {}
            () = self.state.notify.notified() => {}
        }
    }
}

impl Drop for OutputWake {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn follow(socket: std::path::PathBuf, terminal: ResourceId, state: Arc<WakeState>) {
    let Ok(mut conn) = Connection::connect(&socket).await else {
        return;
    };
    let subscribe = FrameKind::SubscribeEvents {
        terminal: Some(terminal),
        after_seq: None,
    };
    if conn.send(&subscribe).await.is_err() {
        return;
    }
    while let Ok(frame) = conn.recv().await {
        let FrameKind::Event { event, .. } = frame else {
            continue;
        };
        let in_burst = match event {
            AgentEvent::Dirty => true,
            AgentEvent::Idle => false,
            _ => continue,
        };
        state.in_burst.store(in_burst, Ordering::Relaxed);
        state.notify.notify_one();
    }
}
