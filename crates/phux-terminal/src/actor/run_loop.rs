//! The [`TerminalActor`] event loop (`run`).

use std::ops::ControlFlow;

use super::{
    AgentDetector, Bytes, EncodedInputRequest, IDLE_POLL, MAX_INPUT_COALESCE, MAX_PTY_COALESCE,
    MAX_PTY_COALESCE_BYTES, ProcessHandoff, PtyEvent, RESIZE_SETTLES, ResizeRequest,
    ResourceOutput, ScreenReply, ScreenRequest, SetDefaultColorsRequest, SnapshotBytes,
    SnapshotRequest, TerminalActor, TerminalInput, TextRequest, debug, error, mpsc, warn,
};
use crate::grid::SynthesisError;

#[path = "run_loop_service.rs"]
mod service;

#[path = "run_loop_drive.rs"]
mod drive;
#[path = "run_loop_helpers.rs"]
mod helpers;
#[path = "run_loop_ingress.rs"]
mod ingress;
#[path = "run_loop_replies.rs"]
mod replies;
pub(super) use helpers::icount_join_pty_burst;
use helpers::{armed_interval, interval_at, join_pty_burst, sleep_until};
#[cfg(test)]
#[path = "tests_run_loop.rs"]
mod tests;

#[cfg(test)]
#[path = "tests_run_loop_service.rs"]
mod tests_service;

#[cfg(test)]
#[path = "tests_process_lifetime.rs"]
mod tests_process_lifetime;

/// One bounded PTY read burst and why the drain stopped.
struct PtyBurst {
    /// The chunks to write to the `Terminal` and broadcast as one frame.
    payload: Bytes,
    /// Reader chunks folded into `payload` (`pty.burst.chunks`).
    chunks: u64,
    /// A queued EOF was observed while draining; handle it after the flush.
    saw_eof: bool,
    /// The drain stopped at the byte cap (more output likely queued), so the
    /// loop yields before the next bounded parse.
    hit_byte_cap: bool,
}

/// Loop-local timers owned by [`TerminalActor::run`].
struct RunLoopState {
    /// Looks whether output has settled; armed only in a burst of it.
    idle_tick: tokio::time::Interval,
    /// Agent-detector cadence; another one when the detector asks for it.
    detect_tick: tokio::time::Interval,
    /// Polls for a due scrollback save; armed only while one is owed.
    keep_tick: tokio::time::Interval,
    /// Round-robin service opportunity owed after a bounded ingress turn.
    service: service::ServiceRotation,
}

impl TerminalActor {
    /// Tear the PTY down after the token was cancelled.
    async fn shutdown_from_cancel(&mut self) {
        self.keep_now();
        debug!("TerminalActor cancellation token fired");
        self.process.shutdown_pty().await;
    }

    /// Service one PTY event, and tell the exit watcher if the program is
    /// gone. `Break` means the raw output sequence is exhausted.
    async fn service_ingress_turn(&mut self, event: Option<PtyEvent>) -> ControlFlow<()> {
        let is_output = matches!(event, Some(PtyEvent::Bytes { .. }));
        self.service_pty_event(event).await?;
        self.notify_exit().await;
        if is_output && self.resize_echo_ready() {
            self.tell_resized();
        }
        ControlFlow::Continue(())
    }

    /// After PTY EOF: apply the size that waits, so that the last picture has
    /// it, and tell the exit watcher.
    pub(super) async fn notify_exit(&mut self) {
        let Some(exit) = (self.process.exit.as_ref())
            .filter(|_| self.process.pty_rx.is_none() && self.core.exit_notify.is_some())
        else {
            return;
        };
        let outcome = phux_core::process::ExitOutcome {
            status: exit.status,
            signal: exit.signal,
        };
        while let Ok(size) = self.resize_rx.try_recv() {
            self.service_resize_request(size);
        }
        if self.resized_at.is_some() {
            self.tell_resized();
        }
        tokio::task::yield_now().await;
        self.core.notify_exit(outcome);
    }

    /// Everyone draws anew after a reflow. After a key, that is with the first
    /// reply instead of when the sizes have settled.
    fn resize_echo_ready(&self) -> bool {
        self.resized_at.is_some()
            && self
                .process
                .pty
                .as_ref()
                .is_some_and(|pty| pty.fast.input_since_reflow())
    }

    /// Apply one resize request. An unchanged size is not told.
    pub(super) fn service_resize_request(&mut self, size: ResizeRequest) {
        let has_reflowed = self.handle_resize(size.cols, size.rows, size.cell_px);
        self.resize_rx.applied();
        if has_reflowed {
            self.resized_at = Some(tokio::time::Instant::now() + RESIZE_SETTLES);
        }
    }

    pub(super) fn tell_resized(&mut self) {
        self.resized_at = None;
        let _ = self.core.output_tx.send(ResourceOutput::Resized);
    }

    /// Re-derive agent state and re-arm the detector cadence it asks for.
    fn service_detect_tick(&mut self, scheduled: tokio::time::Instant, state: &mut RunLoopState) {
        crate::perf::RUNTIME_DETECT_TICK_LATE.record_duration(scheduled.elapsed());
        // An interval keeps its period, so another cadence is another interval.
        if let Some(next) = self.detect_tick()
            && next != state.detect_tick.period()
        {
            state.detect_tick = interval_at(tokio::time::Instant::now() + next, next);
        }
    }

    /// Install the agent detector at run start, so the grace
    /// anchors when the child begins painting. Every PTY-backed actor with a
    /// sink gets one: it also samples the foreground process and the ports
    /// the pane listens on, so an empty rule set (`PHUX_AGENT_DETECT=0`)
    /// only means no program is ever identified as an agent.
    fn install_agent_detector(&mut self) {
        let rules = crate::agent_detect::rules::global();
        if self.process.pty.is_some() && self.agent_state_sink.is_some() {
            let mut detector = AgentDetector::new(rules, std::time::Instant::now());
            // Only the spawn path can ask about a live
            // `AgentSession` child; without a probe the answer is "no".
            if let Some(probe) = self.live_session_probe.clone() {
                detector.set_live_session_probe(probe);
            }
            self.agent_detect = Some(detector);
        }
    }
}
