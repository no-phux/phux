//! Agent-event sourcing and supervisory control for [`TerminalActor`]:
//! event sinks and subscribers, the agent-state detector tick, events
//! sourced from engine effects (OSC 133, bell, OSC 7501), dirty/idle coalescing, cwd tracking, and signal
//! delivery.

use super::{
    AgentDetectEvent, AgentEvent, AskMarker, ControlAction, ControlRequest, DetectOutcome,
    ResourceLifecycle, TerminalActor, TerminalSignal, effects, mpsc, plain_title, trace,
};
use crate::agent_detect::DetectedState;
use phux_agent_session::asked::AskedPayload;

impl TerminalActor {
    /// Wire the agent-event sink; the runtime drains it into the
    /// event journal. Set before `spawn_local`.
    pub fn set_event_sink(&mut self, sink: impl Into<phux_resource::event_sink::EventSink>) {
        self.event_sink = Some(sink.into());
    }

    /// Emit one agent event without blocking. A full sink drops and counts,
    /// journaled as a `source_gap`.
    pub(super) fn emit_event(&self, event: AgentEvent) {
        if let Some(sink) = self.event_sink.as_ref() {
            sink.emit(event);
        }
    }

    /// Emit a signal's `terminal_control`, attributed to the client that
    /// sent it and to its `operation_id` when keyed.
    pub(super) fn emit_signal_control(
        &self,
        action: ControlAction,
        input_holder: Option<phux_protocol::ClientId>,
        by: phux_protocol::ClientId,
        operation_id: Option<phux_protocol::ids::IdempotencyKey>,
    ) {
        let event = AgentEvent::TerminalControl {
            lifecycle: self.process.lifecycle,
            exit_status: None,
            input_holder,
            action,
            actor: Some(by),
        };
        if let Some(sink) = self.event_sink.as_ref() {
            sink.emit_keyed(event, operation_id);
        }
    }

    /// Wire the detector's sink, drained by
    /// `spawn_agent_state_drain`. Crate-private: [`AgentDetectEvent`] is not
    /// a wire type.
    pub fn set_agent_state_sink(&mut self, sink: mpsc::Sender<AgentDetectEvent>) {
        self.agent_state_sink = Some(sink);
    }

    /// Whether this actor drives a PTY child, the precondition for an agent
    /// detector (a no-PTY pane has no foreground process to identify).
    pub const fn has_pty(&self) -> bool {
        self.process.pty.is_some()
    }

    /// Subscribe to authoritative OSC 7501 state before starting this actor.
    pub fn subscribe_program_status(
        &mut self,
    ) -> tokio::sync::watch::Receiver<Vec<super::program_status::Record>> {
        let (tx, rx) = tokio::sync::watch::channel(self.program_status.snapshot());
        self.program_status_sink = Some(tx);
        rx
    }

    /// Subscribe to the OSC 7501 `resume=` token before starting this actor.
    pub fn subscribe_resume(
        &mut self,
    ) -> tokio::sync::watch::Receiver<Option<phux_core::ResumeToken>> {
        self.resume.subscribe()
    }

    /// Subscribe to OSC 7577 record changes before starting this actor.
    pub fn subscribe_program_resume(
        &mut self,
    ) -> tokio::sync::mpsc::UnboundedReceiver<phux_core::ProgramResumeUpdate> {
        self.program_resume.subscribe()
    }

    pub(crate) fn set_program_resume_token(&mut self, token: String) {
        self.program_resume.set_token(token);
    }

    pub(crate) fn seed_program_resume_clock(&mut self, pid: u32, time: u64) {
        self.program_resume.seed_clock(pid, time);
    }

    pub(super) fn observe_program_resume(&mut self, bytes: &[u8]) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |duration| duration.as_secs());
        let process = &self.process;
        self.program_resume
            .observe(bytes, now, |pid| process.reporter_trusted(pid));
    }

    /// Subscribe to OSC 9 / OSC 777 notifications before starting this
    /// actor. Only live output reports; an upgrade seed's replay does not.
    pub fn subscribe_program_note(
        &mut self,
    ) -> tokio::sync::watch::Receiver<Option<phux_terminal_api::agent_detect::ProgramNote>> {
        let (tx, rx) = tokio::sync::watch::channel(None);
        self.program_note_sink = Some(tx);
        rx
    }

    pub(super) fn publish_program_status(&self) {
        if let Some(sink) = &self.program_status_sink {
            sink.send_replace(self.program_status.snapshot());
        }
    }

    /// Keep only the program status a seed write reported. An upgrade seed
    /// carries the old image's reports after its grid replay.
    pub(super) fn restore_program_status(&mut self) {
        for effect in self.effects.take() {
            if let effects::Effect::ProgramStatus(update) = effect {
                self.program_status.apply(update);
            }
        }
    }

    /// Wire the live-`AgentSession`-child probe; it depends on
    /// `ServerState`, which the pane never holds.
    pub fn set_live_session_probe(
        &mut self,
        probe: phux_terminal_api::agent_detect::LiveSessionProbe,
    ) {
        self.live_session_probe = Some(probe);
    }

    /// Bind the producer channel of the `AgentSession` child just spawned
    /// under this Terminal. The latest session wins.
    pub(crate) fn bind_agent_session(
        &mut self,
        append: mpsc::Sender<phux_agent_session::session::AppendRequest>,
    ) {
        self.agent_session_append = Some(append);
    }

    /// Best-effort detector emission; dropping is safe because the detector
    /// re-derives every tick.
    pub(super) fn emit_agent_state(&self, event: AgentDetectEvent) {
        let _ = self.try_emit_agent_state(event);
    }

    /// Scan PTY output about to be written to the engine, which drops
    /// OSC 1337 user variables, for a `phux_icon` change.
    pub(super) fn observe_icon(&mut self, bytes: &[u8]) {
        if let Some(icon) = self.icon.scan(bytes) {
            self.icon_owed = Some(icon);
        }
    }

    /// Hand the sink a pending icon change; a full sink keeps it for the
    /// next write or detector tick.
    fn flush_icon(&mut self) {
        if let Some(icon) = self.icon_owed.take()
            && !self.try_emit_agent_state(AgentDetectEvent::Icon(icon.clone()))
            && self.agent_state_sink.is_some()
        {
            self.icon_owed = Some(icon);
        }
    }

    pub(super) fn try_emit_agent_state(&self, event: AgentDetectEvent) -> bool {
        if let Some(sink) = self.agent_state_sink.as_ref() {
            return sink.try_send(event).is_ok();
        }
        false
    }

    /// Enqueue `edge`'s pending observation; a full queue keeps it for the
    /// next tick.
    fn send_edge<T: Clone + PartialEq>(
        &self,
        edge: &mut crate::agent_detect::Edge<T>,
        event: fn(T) -> AgentDetectEvent,
    ) {
        let Some(value) = edge.take() else { return };
        if self.try_emit_agent_state(event(value.clone())) {
            edge.sent(value);
        } else {
            edge.retry(value);
        }
    }

    /// The engine's OSC 0/2 title, or `None` when unset. Read from the
    /// engine rather than `last_title`, which only syncs on PTY output (a
    /// seeded or freshly resumed pane has an engine title before any chunk);
    /// falls back to `last_title` while the terminal is on loan.
    pub(super) fn live_osc_title(&self) -> Option<String> {
        let engine = self.terminal.borrow().try_terminal().and_then(|terminal| {
            terminal
                .title()
                .ok()
                .map(|title| String::from_utf8_lossy(title).into_owned())
        });
        let title = engine.unwrap_or_else(|| self.last_title.clone());
        Some(plain_title(&title)).filter(|t| !t.is_empty())
    }

    /// Sync `last_title` with libghostty's OSC 0/2 title; `true` on change.
    pub(super) fn refresh_title(&mut self) -> bool {
        let next: Option<String> = {
            let canonical = self.terminal.borrow();
            // On loan: the title cannot have changed without a deferred write.
            let current = canonical
                .try_terminal()
                .and_then(|terminal| terminal.title().ok())
                .unwrap_or(b"");
            let current = String::from_utf8_lossy(current);
            (current != self.last_title).then(|| current.into_owned())
        }; // borrow released here — required
        match next {
            Some(title) => {
                self.last_title = title;
                true
            }
            None => false,
        }
    }

    /// Right-trimmed live-viewport rows: the detector's only grid read.
    /// Reads through the state-sync tick's pooled render state without
    /// clearing its dirty flags, so an agent pane's next tick stays
    /// incremental.
    pub(super) fn viewport_lines(&self) -> Option<Vec<String>> {
        let canonical = self.terminal.borrow();
        let terminal = canonical.try_terminal()?;
        let _timer = crate::perf::AGENT_VIEWPORT.timer();
        let mut synth = self.synth.borrow_mut();
        match synth.screen_state_with_scrollback(terminal, 0, None, false) {
            Ok(state) => Some(state.lines),
            Err(err) => {
                trace!(error = %err, "agent-detect: viewport read failed; skipping tick");
                None
            }
        }
    }

    /// The PTY master's fd, while the actor has one.
    fn master_fd(&self) -> Option<std::os::fd::RawFd> {
        let pty = self.process.pty.as_ref()?;
        pty.master.lock().ok()?.as_raw_fd()
    }

    /// Read the tty's modes when output arrives: `sudo` and `ssh` turn echo
    /// off before they print their prompt, so the prompt's own bytes reveal
    /// it far sooner than the detector's next tick, before the first key of
    /// the password. One `tcgetattr` per output batch; no rate limit, since
    /// a skipped batch could be the prompt itself.
    pub(super) fn probe_password_on_output(&mut self) {
        if self.agent_detect.is_some() && !std::mem::replace(&mut self.occupant_sampled, true) {
            // The first output: the program is running, so name it now.
            // The tick reads the tty's modes too.
            let _ = self.detect_tick();
            return;
        }
        let Some(mut detector) = self.agent_detect.take() else {
            return;
        };
        let reading = self
            .master_fd()
            .and_then(phux_resource::proc_query::line_modes);
        detector.observe_line_modes(reading);
        self.send_edge(&mut detector.occupant, AgentDetectEvent::Occupant);
        self.agent_detect = Some(detector);
    }

    /// One detector tick; returns the interval to re-arm at. The
    /// detector is taken out of its `Option` for the borrow and always put
    /// back.
    pub(super) fn detect_tick(&mut self) -> Option<std::time::Duration> {
        let mut detector = self.agent_detect.take()?;
        let _timer = crate::perf::AGENT_DETECT.timer();
        let now = std::time::Instant::now();
        // The detector's own dirty flag (the tick's is cleared far more
        // often). Consumed only by a scan that happened: an unidentified pane
        // skips scans, and eating the flag then lost the mutation that
        // painted the dialog. A failed projection keeps it set too.
        let dirty = self.agent_dirty_since_detect;
        let screen = if self.program_status.is_empty() && detector.wants_screen(dirty) {
            let lines = self.viewport_lines();
            if lines.is_some() {
                self.agent_dirty_since_detect = false;
            }
            lines
        } else {
            None
        };
        let master_fd = self.master_fd();
        let pane_child_pid = self
            .process
            .pty
            .as_ref()
            .and_then(|p| p.child.process_id().and_then(|pid| i32::try_from(pid).ok()));
        let outcome = detector.tick_for_pane(
            now,
            master_fd,
            pane_child_pid,
            &self.last_title,
            &self.last_progress,
            screen.as_deref(),
        );
        detector.observe_line_modes(master_fd.and_then(phux_resource::proc_query::line_modes));
        let next = detector.interval();
        self.flush_icon();
        self.send_edge(&mut detector.occupant, AgentDetectEvent::Occupant);
        self.send_edge(&mut detector.ports, AgentDetectEvent::Ports);
        self.agent_detect = Some(detector);

        match outcome {
            DetectOutcome::Quiet => {}
            DetectOutcome::Publish(report) => {
                self.emit_agent_state(AgentDetectEvent::State(report));
            }
            DetectOutcome::Reidentified { kind, name } => {
                self.emit_agent_state(AgentDetectEvent::Reidentified { kind, name });
            }
            DetectOutcome::Retract => self.emit_agent_state(AgentDetectEvent::Retract),
        }
        Some(next)
    }

    /// Test-only: write a PTY chunk and source its events, like the ingest
    /// path.
    #[cfg(test)]
    pub(super) fn feed_for_test(&mut self, chunk: &[u8]) {
        self.observe_resume(chunk);
        self.observe_program_resume(chunk);
        self.observe_icon(chunk);
        self.vt_write_for_test(chunk);
        self.source_events();
    }

    /// Source semantic events and state from the effects the last write
    /// queued.
    pub(super) fn source_events(&mut self) {
        let effects = self.effects.take();
        // Unconditional, even with no listener: the detector reads the title.
        let title_changed = self.refresh_title();
        self.observe_effects(&effects);
        self.probe_password_on_output();
        if self.event_sink.is_none() {
            return;
        }
        self.output_since_idle_tick = true;
        // OSC 133 marks first so a command boundary precedes its burst.
        for effect in &effects {
            match effect {
                effects::Effect::CommandStart => self.emit_event(AgentEvent::CommandStarted),
                effects::Effect::CommandEnd { exit_code } => {
                    self.emit_event(AgentEvent::CommandFinished {
                        exit_code: *exit_code,
                    });
                    // Back at a prompt: any `cd` has landed.
                    self.check_cwd_changed();
                }
                effects::Effect::PromptStart
                | effects::Effect::InputStart
                | effects::Effect::Progress(_)
                | effects::Effect::ProgramStatus(_)
                | effects::Effect::Note(_)
                | effects::Effect::Bell => {}
            }
        }
        // OSC 9 and 777 ask for a person too: a bell with words, so every
        // client tags the row and counts it whatever it does with the note.
        if effects
            .iter()
            .any(|effect| matches!(effect, effects::Effect::Bell | effects::Effect::Note(_)))
        {
            self.emit_event(AgentEvent::Bell);
        }
        if title_changed {
            self.emit_event(AgentEvent::TitleChanged {
                title: plain_title(&self.last_title),
            });
        }
        // `phux-ask` title sentinel. `AskedDetector` in
        // `ServerState` ranks and coalesces; `last_ask` only keeps a stable
        // title from reporting per chunk. Both edges ship (a clear matters).
        // Re-parse only on a title change or an owed retry.
        if title_changed || self.ask_retry_owed {
            self.source_ask_marker();
        }
        // One `dirty` per burst; `idle` from the tick closes it.
        if !self.in_output_burst {
            self.in_output_burst = true;
            self.emit_event(AgentEvent::Dirty);
        }
    }

    /// Fold effects in stream order; a prompt only expires active records.
    /// A full reset reaches the records as a root clear.
    fn observe_effects(&mut self, effects: &[effects::Effect]) {
        self.observe_command(effects);
        let mut changed = false;
        for effect in effects {
            self.process.prompt.observe(effect);
            match effect {
                effects::Effect::Progress(progress) => self.last_progress.clone_from(progress),
                effects::Effect::ProgramStatus(update) => {
                    changed |= self.program_status.apply(update.clone());
                }
                // A prompt expires working and blocked records. It does not
                // clear `resume=`: a prompt in the same write used to, and a
                // forged OSC 133 `A` must not wipe a stored token.
                effects::Effect::PromptStart => {
                    changed |= self.program_status.expire_active();
                }
                effects::Effect::Note(note) => {
                    if let Some(sink) = &self.program_note_sink {
                        sink.send_replace(Some(note.clone()));
                    }
                }
                _ => {}
            }
        }
        self.flush_icon();
        // A native cut can replay the child's last bytes after EOF was observed.
        if self.process.exit.is_some() {
            changed |= self.program_status.expire_active();
        }
        if changed {
            self.publish_program_status();
        }
    }

    /// Re-derive the ask marker from the title and ship the edge.
    pub(super) fn source_ask_marker(&mut self) {
        let current_ask = AskMarker::parse(&self.last_title);
        if current_ask == self.last_ask {
            self.ask_retry_owed = false;
            return;
        }
        let ask = current_ask.as_ref().map(|marker| AskedPayload {
            id: marker.id.clone(),
            question: marker.question.clone(),
            suggestions: marker.suggestions.clone(),
            // Waiting time is rendered client-side from receipt.
            elapsed_seconds: None,
            resource: None,
        });
        // Advance the mirror only once the edge is in flight: asks are
        // edge-triggered, so a refused one must be retried.
        if self.try_emit_agent_state(AgentDetectEvent::AskSentinel(ask))
            || self.agent_state_sink.is_none()
        {
            self.last_ask = current_ask;
            self.ask_retry_owed = false;
        } else {
            self.ask_retry_owed = true;
        }
    }

    /// Emit `idle` on the first tick after a burst with no new output.
    pub(super) fn maybe_emit_idle(&mut self) {
        let had_output = std::mem::take(&mut self.output_since_idle_tick);
        if self.in_output_burst && !had_output {
            self.in_output_burst = false;
            self.emit_event(AgentEvent::Idle);
            // Settling is the fallback prompt boundary for shells without
            // OSC 133.
            self.check_cwd_changed();
        }
    }

    /// Re-query the child's kernel cwd and emit [`AgentEvent::CwdChanged`]
    /// on a change. Best-effort; the first successful observation always
    /// emits so the starting directory is announced.
    pub(super) fn check_cwd_changed(&self) {
        let Some(pid) = self.process.pty.as_ref().and_then(|p| p.child.process_id()) else {
            return;
        };
        let query_started = std::time::Instant::now();
        let cwd = phux_resource::cwd_query::process_cwd(pid);
        crate::perf::PROC_CWD_QUERY.record_elapsed(query_started);
        let Some(cwd) = cwd else {
            return;
        };
        self.emit_agent_state(AgentDetectEvent::Settled(cwd.clone()));
        let cwd = cwd.to_string_lossy().into_owned();
        // First observation always announces (late consumers need it).
        let first_observation = !self.cwd_announced.replace(true);
        if !first_observation && *self.last_known_cwd.borrow() == cwd {
            return;
        }
        self.last_known_cwd.borrow_mut().clone_from(&cwd);
        self.emit_event(AgentEvent::CwdChanged { cwd });
    }
}

mod control;

#[allow(unused_imports, reason = "re-export for siblings")]
use control::*;
