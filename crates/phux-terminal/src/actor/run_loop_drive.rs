use super::{IDLE_POLL, RunLoopState, TerminalActor, armed_interval, debug, service, sleep_until};
use crate::actor::spawn::recv_or_pending;

impl TerminalActor {
    /// Run the actor's event loop until shutdown.
    pub async fn run(mut self) {
        debug!(
            cols = self.cols,
            rows = self.rows,
            has_pty = self.process.pty.is_some(),
            "TerminalActor started",
        );

        let mut state = self.arm_run_loop().await;
        self.drive_run_loop(&mut state).await;
    }

    /// Arm the timers and the detector.
    pub(super) async fn arm_run_loop(&mut self) -> RunLoopState {
        let idle_tick = armed_interval(IDLE_POLL).await;

        self.install_agent_detector();
        // A resumed pane's title came with its seed, before any sink, and a
        // program waiting on its title question prints nothing.
        self.source_ask_marker();
        let detect_tick = armed_interval(crate::agent_detect::TICK_UNIDENTIFIED).await;

        let keep_tick = armed_interval(super::super::keep::POLL).await;
        // A pane that an upgrade carried over may have a long history and nothing more to print.
        self.owe_packing();

        RunLoopState {
            idle_tick,
            detect_tick,
            keep_tick,
            service: service::ServiceRotation::default(),
        }
    }

    /// Drive the `select!` until cancel, sequence exhaustion, or every
    /// mailbox closes.
    #[expect(
        clippy::cognitive_complexity,
        reason = "one biased select! whose arms are each a single handler call; the macro expansion carries the score, and splitting the select would break its priority order"
    )]
    pub(super) async fn drive_run_loop(&mut self, state: &mut RunLoopState) {
        loop {
            let (packing_at, resized_at) = (self.packing_at(), self.resized_at);

            tokio::select! {
                biased;

                () = self.core.token.cancelled() => {
                    self.shutdown_from_cancel().await;
                    return;
                }

                // Encoded input from the input lane: highest priority.
                Some(request) = self.process.encoded_input_rx.recv() =>
                    self.service_encoded_input_batch(request),

                // Inline input (ROUTE_INPUT and attached input events), encoded here.
                // Before PTY output so keystrokes are not starved; batch
                // bounded by `MAX_INPUT_COALESCE`.
                Some(input) = self.process.input_rx.recv() =>
                    self.service_input_batch(&input),

                // Apply admitted geometry before a screen is read or another PTY
                // turn; output pressure cannot starve the final size.
                Some(req) = self.resize_rx.recv() => self.service_resize_request(req),

                // Never await here: offer one ready service, then let ingress
                // continue. The rotation includes timers and cannot be monopolized
                // by a single busy control channel.
                () = std::future::ready(()), if state.service.due =>
                    self.service_pending_turn(state),

                event = recv_or_pending(self.process.pty_rx.as_mut()) => {
                    state.service.due = true;
                    if self.service_ingress_turn(event).await.is_break() {
                        return;
                    }
                },

                Some(req) = self.snapshot_rx.recv() =>
                    self.reply_bounded_snapshot(req),

                Some(req) = self.set_default_colors_rx.recv() =>
                    self.install_client_default_colors(req),

                Some(req) = self.screen_rx.recv() =>
                    self.reply_screen_state(req),

                Some(req) = self.upgrade_rx.recv() =>
                    self.leave(req),

                step = self.leave.next() => self.leave_step(step),

                Some(req) = self.process_rx.recv() => self.reply_process_facet(req),

                // Once the sizes have settled.
                () = sleep_until(resized_at) => self.tell_resized(),

                // Supervisory control: signals.
                Some(req) = self.control_rx.recv() => self.handle_control_request(req),

                // The agent running here: bindings, evidence, invalidation.
                Some(req) = self.agent_parent_rx.recv() => self.handle_agent_parent_request(req),

                // Disarmed unless output may have settled, so an idle pane has
                // no timer wakeups.
                _ = state.idle_tick.tick(), if self.in_output_burst => self.maybe_emit_idle(),

                // Agent-state detector: driven only by this
                // adaptive interval, never by PTY bytes.
                scheduled = state.detect_tick.tick(), if self.agent_detect.is_some() =>
                    self.service_detect_tick(scheduled, state),

                // `[restore] scrollback`: disarmed unless a save is owed.
                _ = state.keep_tick.tick(), if self.keep_owed() =>
                    self.service_keep(),

                // Disarmed once the history is packed.
                () = sleep_until(packing_at) =>
                    self.service_packing(),

                Some(req) = self.text_rx.recv() =>
                    self.reply_text_block(req),

                else => break,
            }
        }
    }
}
