//! Raw and acknowledged input delivery.

use super::subscriptions::{Origin, RIDES_SHARED_PUMP};
use super::{
    ControlPlane, Event, FocusEvent, FrameKind, InputEvent, InputOperationId, KeyEvent,
    MAX_APPLY_INPUT_COMMAND_BODY, MouseEvent, PasteEvent, PasteTrust, Pending, ResourceId, Status,
    keys,
};
use phux_client_core::input_replay::{
    InputSubmission, ReplayPolicy, UserPasteDelivery, user_paste_delivery,
};
use phux_protocol::input::key::PhysicalKey;
use phux_protocol::wire::frame::MAX_FRAME_LEN;

/// Exact encoded `APPLY_INPUT` command-body overhead of a local
/// [`paste_then_key`] batch beyond its text: the tag, operation id, local
/// terminal id, and event count, then each event's `u32` record length, tag,
/// and fixed body (a paste's trust and data length, a named key's fields).
const APPLY_LINE_OVERHEAD: usize = 54;
/// The same overhead for a local single-[`paste`] batch.
const APPLY_PASTE_OVERHEAD: usize = 34;

/// The most one raw paste frame carries. Past the protocol's frame cap the
/// server would drop the connection, so the frame is never built; the margin
/// holds the frame's own fields.
pub(super) const MAX_RAW_PASTE: usize = MAX_FRAME_LEN as usize - 4096;

/// One paste of `text`, the batch `apply_paste` and `apply_user_paste` send.
fn paste(text: &str, trust: PasteTrust) -> Vec<InputEvent> {
    vec![InputEvent::Paste(PasteEvent {
        trust,
        data: text.as_bytes().to_vec(),
    })]
}

/// A paste of `text`, then `key`: `apply_line` and `apply_tab_completion`.
fn paste_then_key(text: &str, trust: PasteTrust, key: PhysicalKey) -> Vec<InputEvent> {
    let mut events = paste(text, trust);
    events.push(InputEvent::Key(keys::named(key)));
    events
}

impl ControlPlane {
    fn raw_input_blocked(&self, terminal_id: &ResourceId) -> bool {
        if self.delivery_fenced(terminal_id) {
            return true;
        }
        // Session participants and our own spawns are always terminals.
        // Avoid a topology scan for every keystroke on those streams.
        !self.subscriptions.has_any(terminal_id, RIDES_SHARED_PUMP)
            && self.resource_kind_of(terminal_id) == phux_protocol::ResourceKind::Process
    }

    /// Send one structured key event on the raw input path.
    pub fn send_key(&mut self, terminal_id: &ResourceId, event: KeyEvent) -> bool {
        if self.raw_input_blocked(terminal_id) {
            return false;
        }
        self.queue_frame(&FrameKind::InputKey {
            terminal_id: terminal_id.clone(),
            event,
        });
        true
    }

    /// Type `text` as one key event per scalar on the raw path.
    pub fn send_text(&mut self, terminal_id: &ResourceId, text: &str) -> bool {
        if self.raw_input_blocked(terminal_id) {
            return false;
        }
        for event in keys::key_events_for_text(text) {
            self.queue_frame(&FrameKind::InputKey {
                terminal_id: terminal_id.clone(),
                event,
            });
        }
        true
    }

    /// Send a paste as one `INPUT_PASTE` frame; the server brackets it per
    /// the terminal's DEC 2004 state and classifies an untrusted payload.
    pub fn send_paste(
        &mut self,
        terminal_id: &ResourceId,
        data: Vec<u8>,
        trust: PasteTrust,
    ) -> bool {
        if self.raw_input_blocked(terminal_id) || data.len() > MAX_RAW_PASTE {
            return false;
        }
        self.queue_frame(&FrameKind::InputPaste {
            terminal_id: terminal_id.clone(),
            event: PasteEvent { trust, data },
        });
        true
    }

    /// Send one mouse event.
    pub fn send_mouse(&mut self, terminal_id: &ResourceId, event: MouseEvent) -> bool {
        if self.raw_input_blocked(terminal_id) {
            return false;
        }
        self.queue_frame(&FrameKind::InputMouse {
            terminal_id: terminal_id.clone(),
            event,
        });
        true
    }

    /// Report host focus to the terminal.
    ///
    /// Local clipboard focus intent is recorded even before bootstrap or
    /// behind an input fence. Returns whether a wire focus event was queued;
    /// only input-ready terminals send one.
    pub fn send_focus(&mut self, terminal_id: &ResourceId, event: FocusEvent) -> bool {
        if self.resource_kind_of(terminal_id) == phux_protocol::ResourceKind::Process {
            return false;
        }
        let changed = match event {
            FocusEvent::Gained => self.clipboard_focus.as_ref() != Some(terminal_id),
            FocusEvent::Lost => self.clipboard_focus.as_ref() == Some(terminal_id),
        };
        if changed {
            self.clipboard_focus = match event {
                FocusEvent::Gained => Some(terminal_id.clone()),
                FocusEvent::Lost => None,
            };
            // A request belongs to the focus interval in which it arrived,
            // not whichever terminal happens to be focused at the next drain.
            self.events
                .retain(|event| !matches!(event, Event::ClipboardWrite { .. }));
            self.clipboard_event_bytes = 0;
        }
        if !self.input_ready(terminal_id) {
            return false;
        }
        self.queue_frame(&FrameKind::InputFocus {
            terminal_id: terminal_id.clone(),
            event,
        });
        true
    }

    /// Atomically deliver a composed line and Enter through the
    /// acknowledged path. Returns the correlation [`Event::InputDelivery`]
    /// resolves.
    pub fn apply_line(&mut self, terminal_id: &ResourceId, text: &str) -> u64 {
        self.apply_line_with_trust(
            terminal_id,
            text,
            PasteTrust::Trusted,
            ReplayPolicy::SameServer,
        )
    }

    pub(super) fn apply_line_with_trust(
        &mut self,
        terminal_id: &ResourceId,
        text: &str,
        trust: PasteTrust,
        policy: ReplayPolicy,
    ) -> u64 {
        if text.len() > MAX_APPLY_INPUT_COMMAND_BODY - APPLY_LINE_OVERHEAD {
            return self.refuse_acknowledged_input("input exceeds the 64 KiB command limit");
        }
        let events = paste_then_key(text, trust, PhysicalKey::Enter);
        self.begin_acknowledged_input(terminal_id, events, policy)
    }

    /// Atomically deliver one untrusted paste through the acknowledged
    /// path, surfacing the server's safety-policy refusal.
    pub fn apply_paste(&mut self, terminal_id: &ResourceId, text: &str) -> u64 {
        if text.len() > MAX_APPLY_INPUT_COMMAND_BODY - APPLY_PASTE_OVERHEAD {
            return self.refuse_acknowledged_input("input exceeds the 64 KiB command limit");
        }
        self.begin_acknowledged_input(
            terminal_id,
            paste(text, PasteTrust::Untrusted),
            ReplayPolicy::SameServer,
        )
    }

    /// Submit the user's clipboard paste. The borrowed portable policy chooses
    /// acknowledged delivery or one atomic raw fallback before copying bytes.
    /// Local queue acceptance never claims server admission or delivery.
    pub fn apply_user_paste(&mut self, terminal_id: &ResourceId, text: &str) -> InputSubmission {
        match user_paste_delivery(
            text,
            matches!(terminal_id, ResourceId::Local { .. }),
            self.input_replay.must_order_after(terminal_id),
            self.delivery_fenced(terminal_id),
        ) {
            UserPasteDelivery::Acknowledged => self.submit_acknowledged_input(
                terminal_id,
                paste(text, PasteTrust::Trusted),
                ReplayPolicy::SameServer,
            ),
            UserPasteDelivery::Raw => {
                if self.send_paste(terminal_id, text.as_bytes().to_vec(), PasteTrust::Trusted) {
                    InputSubmission::QueuedRaw
                } else {
                    InputSubmission::Refused {
                        delivery_id: self
                            .refuse_acknowledged_input("delivery to this terminal is fenced"),
                    }
                }
            }
            UserPasteDelivery::Refused(message) => InputSubmission::Refused {
                delivery_id: self.refuse_acknowledged_input(message),
            },
        }
    }

    /// Atomically flush a draft and press Tab through the acknowledged
    /// path, so a reconnect can neither reorder nor duplicate them.
    pub fn apply_tab_completion(&mut self, terminal_id: &ResourceId, text: &str) -> u64 {
        if text.len() > MAX_APPLY_INPUT_COMMAND_BODY - APPLY_LINE_OVERHEAD {
            return self.refuse_acknowledged_input("input exceeds the 64 KiB command limit");
        }
        let events = paste_then_key(text, PasteTrust::Untrusted, PhysicalKey::Tab);
        self.begin_acknowledged_input(terminal_id, events, ReplayPolicy::SameServer)
    }

    /// Whether the terminal's shell is running a command, as this
    /// connection's shell events report it: `Some(true)` after a start
    /// (OSC 133 C), `Some(false)` after a finish (OSC 133 D) or the shell's
    /// exit, `None` before either. A start that predates the connection is
    /// `None`.
    #[must_use]
    pub fn command_state(&self, terminal_id: &ResourceId) -> Option<bool> {
        self.command_states.get(terminal_id).copied()
    }

    /// Whether raw input for the terminal would pass the server's gate
    /// right now: attached with no `DETACHED` since, a published replica, no
    /// delivery fence, and either the attached session's terminal or a
    /// confirmed per-terminal subscription.
    #[must_use]
    pub fn input_ready(&self, terminal_id: &ResourceId) -> bool {
        if self.status != Status::Attached || self.attach_ended || self.delivery_fenced(terminal_id)
        {
            return false;
        }
        if !self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.input_ready(terminal_id))
        {
            return false;
        }
        self.subscriptions.has_any(terminal_id, RIDES_SHARED_PUMP)
            || (self.subscriptions.has(terminal_id, Origin::AttachResource)
                && !self.pending.values().any(
                    |pending| matches!(pending, Pending::AttachTerminal(id) if id == terminal_id),
                ))
    }
}

/// Mint a fresh non-zero 128-bit acknowledged-input operation id.
#[must_use]
pub fn mint_input_operation_id() -> InputOperationId {
    loop {
        if let Some(id) = InputOperationId::new(uuid::Uuid::new_v4().into_bytes()) {
            return id;
        }
    }
}

#[cfg(test)]
mod tests;
