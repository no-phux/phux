//! Keys typed while the focused terminal swaps in its next generation.
//!
//! A resize (the phone's keyboard rising, a window drag) retires the
//! terminal's published replica, and the server sends its replacement a
//! moment later. Keys typed in that gap wait here and go in order once it
//! lands, rather than being refused as if the link were down.
//!
//! So do keys typed while a link that was attached dials back, as a phone
//! app's does on coming back from the background: refused, the first key
//! was lost, and the next one that landed took the notice that said so
//! away ("echo" arrived as "cho"). They go only to the server they were
//! typed for, never to a restarted one.

use std::time::Duration;

use phux_client_runtime::control::{ControlPlane, Status};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::MAX_FRAME_LEN;
use rune::Tx;

use super::super::{Desk, NoticeKind};
use super::{INPUT_PAUSED, echo};
use crate::keys::Typed;

/// The most typed input that waits; past it the wait is refused out loud.
const WAIT_BYTES: usize = 4096;
/// How long input waits for the replacement before it is refused, seconds.
const WAIT_FOR: f64 = 3.0;
/// How soon a wait looks again when no frame wakes it first.
const RECHECK: Duration = Duration::from_millis(50);

enum Input {
    Typed(Typed),
    Paste { text: String, epoch: u64 },
}

pub(in crate::desk) struct Waiting {
    terminal: ResourceId,
    inputs: Vec<Input>,
    bytes: usize,
    paste_bytes: usize,
    /// The clock when the first of these keys was typed.
    since: f64,
    /// The server incarnation they were typed for.
    server: Option<Vec<u8>>,
    /// They waited through a redial.
    redial: bool,
}

// Neither typed secrets nor clipboard contents belong in diagnostics.
impl std::fmt::Debug for Waiting {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Waiting")
            .field("terminal", &self.terminal)
            .field("inputs", &self.inputs.len())
            .field("since", &self.since)
            .finish_non_exhaustive()
    }
}

/// Whether a link that was attached is dialing back: input waits for it.
const fn redialing(control: &ControlPlane) -> bool {
    control.attached_once() && matches!(control.status(), Status::Connecting | Status::Negotiated)
}

const fn weight(typed: &Typed) -> usize {
    match typed {
        Typed::Text(text) => text.len(),
        Typed::Key(_) => 1,
    }
}

impl Waiting {
    /// Capture the incarnation and the reason for waiting under the send
    /// lock. A whole redial can finish before the next window poll.
    pub(super) fn admit(control: &ControlPlane, terminal: &ResourceId, since: f64) -> Option<Self> {
        let redial = redialing(control);
        if !redial && !control.input_waits(terminal) {
            return None;
        }
        Some(Self {
            terminal: terminal.clone(),
            inputs: Vec::new(),
            bytes: 0,
            paste_bytes: 0,
            since,
            server: control.server().map(|info| info.id.clone()),
            redial,
        })
    }

    fn matches(&self, control: &ControlPlane, terminal: &ResourceId) -> bool {
        terminal == &self.terminal && self.server.as_ref() == control.server().map(|info| &info.id)
    }

    /// Only hold a paste behind earlier input for this pane. Keep the
    /// clipboard payload budget separate from the small typing budget.
    pub(super) fn push_paste(
        &mut self,
        client: &phux_client_runtime::Client,
        text: &str,
        epoch: u64,
    ) -> Result<(), &'static str> {
        let eligible = client.with_control(|control| {
            epoch == control.connection_epoch()
                && self.matches(control, &self.terminal)
                && (control.input_ready(&self.terminal) || control.input_waits(&self.terminal))
        });
        if !eligible {
            return Err(super::PASTE_OFFLINE);
        }
        if text.is_empty()
            || self.bytes == WAIT_BYTES
            || text.len() > MAX_FRAME_LEN as usize - self.paste_bytes
        {
            return Err("Paste refused; nothing was written.");
        }
        self.bytes += 1;
        self.paste_bytes += text.len();
        self.inputs.push(Input::Paste {
            text: text.to_owned(),
            epoch,
        });
        Ok(())
    }

    fn live(&mut self, control: &ControlPlane) -> bool {
        let dialing = redialing(control);
        self.redial |= dialing;
        // A redial can be attached a poll before its subscription returns.
        dialing
            || (self.redial && control.status() == Status::Attached)
            || control.input_waits(&self.terminal)
    }
}

impl Desk {
    /// A replacement may change bracketed mode before a held paste runs.
    /// Only trust the current mode for immediate pastes.
    pub(super) fn paste_bracketing(&mut self, terminal: &ResourceId) -> Option<bool> {
        let held = self.waiting_on(terminal).is_some();
        let client = self.connection.client.as_ref()?;
        Some(
            !held
                && client
                    .engine()
                    .is_some_and(|engine| engine.bracketed_paste(terminal).unwrap_or(false)),
        )
    }

    pub(super) fn waiting_on(&mut self, terminal: &ResourceId) -> Option<&mut Waiting> {
        self.connection
            .opening
            .waiting
            .as_mut()
            .filter(|wait| &wait.terminal == terminal)
    }

    /// The server can change between a poll and a key, reusing terminal ids.
    /// Check both the view and any queued origin under the send lock.
    pub(super) fn input_matches(
        &self,
        control: &ControlPlane,
        terminal: &ResourceId,
        origin: Option<&Waiting>,
    ) -> bool {
        let server = control.server().map(|info| &info.id);
        self.connection
            .view_server
            .as_ref()
            .is_none_or(|id| Some(id) == server)
            && origin.is_none_or(|wait| wait.matches(control, terminal))
    }

    /// A round trip through another pane can happen entirely between polls.
    pub(in crate::desk) fn cancel_waiting_on(&mut self, old: &ResourceId) {
        let queue = &mut self.connection.opening.waiting;
        if queue.take_if(|wait| &wait.terminal == old).is_some() {
            self.refuse_waiting();
        }
    }

    pub(in crate::desk) fn send_typed(&mut self, typed: &Typed) {
        // Empty text would take an uncounted slot in either queue.
        if weight(typed) == 0 {
            return;
        }
        if self.hold_typed(typed) {
            return;
        }
        if let Some(wait) = self.connection.opening.waiting.as_ref()
            && !self.still_targeted(wait)
        {
            self.connection.opening.waiting = None;
            self.refuse_waiting();
        }
        self.send_or_wait(typed, None);
    }

    fn still_targeted(&self, wait: &Waiting) -> bool {
        let Some((terminal, _)) = self.keyboard() else {
            return false;
        };
        self.connection
            .client
            .as_ref()
            .is_some_and(|client| client.with_control(|control| wait.matches(control, terminal)))
    }

    fn send_or_wait(&mut self, typed: &Typed, origin: Option<&Waiting>) {
        if self.connection.opening.waiting.is_none() {
            self.connection.opening.waiting = self.send_input(
                origin,
                echo::guess(typed),
                |control, terminal| match typed {
                    Typed::Text(text) => control.send_text(terminal, text),
                    Typed::Key(atom) => control.send_key(terminal, atom.clone()),
                },
            );
        }
        let Some(waiting) = self.connection.opening.waiting.as_mut() else {
            return;
        };
        let bytes = weight(typed);
        if bytes > WAIT_BYTES - waiting.bytes {
            self.connection.opening.waiting = None;
            self.refuse_waiting();
            return;
        }
        waiting.bytes += bytes;
        waiting.inputs.push(Input::Typed(typed.clone()));
    }

    /// Send waiting input, in order, once its terminal takes it. It is
    /// refused out loud if the keyboard moved to another terminal, the
    /// attach ended, the link came back to a restarted server, or the
    /// replacement never came.
    pub(in crate::desk) fn tend_waiting(&mut self, tx: &mut Tx) -> bool {
        let Some(mut waiting) = self.connection.opening.waiting.take() else {
            return false;
        };
        let same = self
            .keyboard()
            .is_some_and(|(shown, _)| shown == &waiting.terminal);
        if !same
            || self.switch_covers()
            || self.switching_session()
            || self.clock - waiting.since >= WAIT_FOR
        {
            self.refuse_waiting();
            return true;
        }
        let Some(client) = &self.connection.client else {
            self.refuse_waiting();
            return true;
        };
        let (ready, live) = client.with_control(|control| {
            let ready = control.input_ready(&waiting.terminal);
            let same_server = waiting.matches(control, &waiting.terminal);
            (ready, same_server && (ready || waiting.live(control)))
        });
        if !live {
            self.refuse_waiting();
            return true;
        }
        if !ready {
            self.connection.opening.waiting = Some(waiting);
            tx.wake_after(RECHECK);
            return false;
        }
        // If a key starts another wait, subsequent input joins that queue
        // on the first key's clock. Pastes retain their original epoch.
        for input in &waiting.inputs {
            match input {
                Input::Typed(typed) => self.send_or_wait(typed, Some(&waiting)),
                Input::Paste { text, epoch } if *epoch == self.connection.view_epoch => {
                    self.send_paste(&waiting.terminal, text);
                }
                Input::Paste { .. } => self.say(NoticeKind::Error, super::PASTE_OFFLINE),
            }
        }
        if let Some(again) = self.connection.opening.waiting.as_mut() {
            again.since = waiting.since;
        }
        true
    }

    pub(super) fn refuse_waiting(&mut self) {
        self.input_refusals += 1;
        self.say(NoticeKind::Error, INPUT_PAUSED);
    }
}

#[cfg(test)]
pub(super) mod tests;
