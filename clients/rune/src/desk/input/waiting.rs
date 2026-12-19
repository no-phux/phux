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
use rune::Tx;

use super::super::{Desk, NoticeKind};
use super::INPUT_PAUSED;
use crate::keys::Typed;

/// The most typed input that waits; past it the wait is refused out loud.
const WAIT_BYTES: usize = 4096;
/// How long input waits for the replacement before it is refused, seconds.
const WAIT_FOR: f64 = 3.0;
/// How soon a wait looks again when no frame wakes it first.
const RECHECK: Duration = Duration::from_millis(50);

#[derive(Debug)]
pub(in crate::desk) struct Waiting {
    terminal: ResourceId,
    keys: Vec<Typed>,
    bytes: usize,
    /// The clock when the first of these keys was typed.
    since: f64,
    /// The server incarnation they were typed for.
    server: Option<Vec<u8>>,
    /// They waited through a redial.
    redial: bool,
}

/// Whether a link that was attached is dialing back: input waits for it.
pub(super) const fn redialing(control: &ControlPlane) -> bool {
    control.attached_once() && matches!(control.status(), Status::Connecting | Status::Negotiated)
}

const fn weight(typed: &Typed) -> usize {
    match typed {
        Typed::Text(text) => text.len(),
        Typed::Key(_) => 1,
    }
}

impl Desk {
    /// Queue `typed` behind input already waiting: nothing passes it. True
    /// when it was taken (queued, or refused with the rest past the limit).
    pub(super) fn wait_behind(&mut self, typed: &Typed) -> bool {
        let Some(waiting) = self.connection.opening.waiting.as_mut() else {
            return false;
        };
        if waiting.bytes + weight(typed) > WAIT_BYTES {
            self.connection.opening.waiting = None;
            self.refuse_waiting();
            return true;
        }
        waiting.bytes += weight(typed);
        waiting.keys.push(typed.clone());
        true
    }

    /// Hold `typed` until `terminal`'s next generation takes it.
    pub(super) fn start_waiting(&mut self, terminal: ResourceId, typed: &Typed) {
        self.connection.opening.waiting = Some(Waiting {
            terminal,
            keys: vec![typed.clone()],
            bytes: weight(typed),
            since: self.clock,
            server: self.live_server_identity(),
            redial: false,
        });
    }

    /// Send waiting input, in order, once its terminal takes it. It is
    /// refused out loud if the keyboard moved to another terminal, the
    /// attach ended, the link came back to a restarted server, or the
    /// replacement never came.
    pub(in crate::desk) fn tend_waiting(&mut self, tx: &mut Tx) -> bool {
        let Some(mut waiting) = self.connection.opening.waiting.take() else {
            return false;
        };
        let client = self.connection.client.clone();
        let terminal = &waiting.terminal;
        let ready = client.as_ref().is_some_and(|c| c.input_ready(terminal));
        let status = client.as_ref().map(|c| c.status());
        let dialing = client
            .as_ref()
            .is_some_and(|c| c.with_control(|c| redialing(c)));
        waiting.redial |= dialing;
        // Back from a redial, the window subscribes its terminal again on
        // its next look: the keys wait for that too.
        let live = ready
            || dialing
            || (waiting.redial && status == Some(Status::Attached))
            || client.as_ref().is_some_and(|c| c.input_waits(terminal));
        let same = self.keyboard().is_some_and(|(shown, _)| shown == terminal)
            && (!ready || waiting.server == self.live_server_identity());
        if !same || !live || self.clock - waiting.since >= WAIT_FOR {
            self.refuse_waiting();
            return true;
        }
        if !ready {
            self.connection.opening.waiting = Some(waiting);
            tx.wake_after(RECHECK);
            return false;
        }
        // A key may find the terminal waiting again: it and every key after
        // it wait once more, on the first key's clock.
        for typed in &waiting.keys {
            self.send_typed(typed);
        }
        if let Some(again) = self.connection.opening.waiting.as_mut() {
            again.since = waiting.since;
        }
        true
    }

    fn refuse_waiting(&mut self) {
        self.input_refusals += 1;
        self.say(NoticeKind::Error, INPUT_PAUSED);
    }
}

#[cfg(test)]
mod tests;
