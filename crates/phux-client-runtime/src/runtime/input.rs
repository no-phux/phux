//! Input, subscription, and protocol extension methods.

use super::{Client, ControlPlane, ResourceId, lock};

impl Client {
    /// Submit a validated SDK intent without any terminal-input fallback.
    /// A lost acknowledgement becomes a dedicated Unknown receipt, never replay.
    #[must_use]
    pub fn native_agent_command(
        &self,
        agent_session_id: &ResourceId,
        activation: &str,
        intent: phux_protocol::native_agent::NativeIntent,
    ) -> Option<u64> {
        let operation = self
            .inner
            .with(|control| control.native_agent_command(agent_session_id, activation, intent));
        if operation.is_some() {
            self.nudge();
        }
        operation
    }

    /// Read the executing host's native integration catalog; the correlated
    /// reply is one lossless `Event::CommandResult`.
    #[must_use]
    pub fn list_native_integrations(&self) -> Option<u32> {
        let request = self.inner.with(ControlPlane::list_native_integrations);
        if request.is_some() {
            self.nudge();
        }
        request
    }

    /// Launch `integration` in `session` at the absolute host directory
    /// `cwd`; the correlated reply is one lossless `Event::CommandResult`.
    /// A lost reply is Unknown and is never resent.
    #[must_use]
    pub fn launch_native_integration(
        &self,
        integration: &str,
        session: phux_protocol::ids::SessionKey,
        cwd: &str,
    ) -> Option<u32> {
        let request = self
            .inner
            .with(|control| control.launch_native_integration(integration, session, cwd));
        if request.is_some() {
            self.nudge();
        }
        request
    }

    /// Forget one exact local catalog/launch correlation after the window's
    /// own budget; nothing is sent or cancelled. See
    /// [`ControlPlane::forget_native_request`].
    #[must_use]
    pub fn forget_native_request(&self, request_id: u32) -> bool {
        self.inner
            .with(|control| control.forget_native_request(request_id))
    }

    /// Atomically deliver a line and Enter through the acknowledged path.
    #[must_use]
    pub fn apply_line(&self, terminal_id: &ResourceId, text: &str) -> u64 {
        self.acknowledged(|control| control.apply_line(terminal_id, text))
    }

    /// Answer the ask `question_id` names, refusing a stale or absent one.
    #[must_use]
    pub fn apply_answer(&self, terminal_id: &ResourceId, question_id: &str, text: &str) -> u64 {
        self.acknowledged(|control| control.apply_answer(terminal_id, question_id, text))
    }

    /// Atomically deliver an untrusted paste through the acknowledged path.
    #[must_use]
    pub fn apply_paste(&self, terminal_id: &ResourceId, text: &str) -> u64 {
        self.acknowledged(|control| control.apply_paste(terminal_id, text))
    }

    /// Atomically flush a draft and press Tab through the acknowledged path.
    #[must_use]
    pub fn apply_tab_completion(&self, terminal_id: &ResourceId, text: &str) -> u64 {
        self.acknowledged(|control| control.apply_tab_completion(terminal_id, text))
    }

    /// Publish an immediate binding-boundary refusal from the runtime's
    /// correlation sequence (for example, an invalid textual resource id).
    #[must_use]
    pub fn refuse_acknowledged_input(&self, message: &str) -> u64 {
        let message = message.to_owned();
        self.acknowledged(|control| control.refuse_acknowledged_input(&message))
    }

    fn acknowledged(&self, f: impl FnOnce(&mut ControlPlane) -> u64) -> u64 {
        let (id, resolved) = self.inner.with(|control| {
            let before = control.has_events();
            let id = f(control);
            (id, !before && control.has_events())
        });
        if resolved {
            self.inner.wake();
        } else {
            // The receipt now waits on the wire. Probe it: a half-open link
            // (a dead NAT mapping, a server gone behind a forward that keeps
            // the socket open) would otherwise hold the receipt until an idle
            // timeout notices, while the consumer still reads as attached.
            // Mid-backoff, the nudge redials at once instead.
            self.nudge();
        }
        id
    }

    /// Submit user clipboard input to the current input-ready execution.
    /// Queue acceptance is distinct from the journal's later delivery receipt.
    pub fn apply_user_paste(
        &self,
        terminal_id: &ResourceId,
        text: &str,
    ) -> phux_client_core::input_replay::InputSubmission {
        self.apply_user_paste_in_epoch(terminal_id, text, None)
    }

    /// A UI holding a pane handle can require its observed transport epoch.
    /// Check it under the same lock as admission and submission.
    pub fn apply_user_paste_in_epoch(
        &self,
        terminal_id: &ResourceId,
        text: &str,
        epoch: Option<u64>,
    ) -> phux_client_core::input_replay::InputSubmission {
        use phux_client_core::input_replay::InputSubmission;
        let result = self.inner.with(|control| {
            // A terminal swapping in a resize's replacement takes the paste:
            // its ordering and receipt don't depend on the client's replica.
            if epoch.is_none_or(|epoch| epoch == control.connection_epoch())
                && (control.input_ready(terminal_id) || control.input_waits(terminal_id))
            {
                control.apply_user_paste(terminal_id, text)
            } else {
                InputSubmission::NotQueued
            }
        });
        match result {
            InputSubmission::AwaitingReceipt { .. } => self.nudge(),
            InputSubmission::Refused { .. } => self.inner.wake(),
            InputSubmission::NotQueued | InputSubmission::QueuedRaw => {}
        }
        result
    }

    /// Whether raw input for the terminal would pass the server's gate now.
    #[must_use]
    pub fn input_ready(&self, terminal_id: &ResourceId) -> bool {
        lock(&self.inner.control).input_ready(terminal_id)
    }

    /// Whether input the terminal can't take now only waits for its next
    /// generation on this live attach; see [`ControlPlane::input_waits`].
    #[must_use]
    pub fn input_waits(&self, terminal_id: &ResourceId) -> bool {
        lock(&self.inner.control).input_waits(terminal_id)
    }

    /// Whether the terminal is fenced behind an unknown delivery.
    #[must_use]
    pub fn delivery_fenced(&self, terminal_id: &ResourceId) -> bool {
        lock(&self.inner.control).delivery_fenced(terminal_id)
    }
}

/// Payload-free input evidence on the current driver attempt's clock.
impl Client {
    /// Record whether typed input reached the local queue, never its payload.
    pub fn trace_input(&self, injected: bool) {
        self.record_input_phase(if injected {
            "input_injected"
        } else {
            "input_refused"
        });
    }

    /// The qualification probe observed readiness and is about to type.
    pub fn trace_input_ready(&self) {
        self.record_input_phase("input_ready");
    }

    fn record_input_phase(&self, phase: &'static str) {
        let trace = *self
            .inner
            .trace
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(trace) = trace {
            trace.record(phase);
        }
    }
}
