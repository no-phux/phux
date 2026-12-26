//! The user's paste: when one may go, what is asked first, and what became of it.

use phux_client_runtime::control::DeliveryOutcome;
use phux_protocol::ids::ResourceId;

use super::super::{Desk, NoticeKind, Pending};
use crate::keys::Shortcut;

pub(super) const PASTE_OFFLINE: &str = "Not connected; nothing was pasted.";

/// A paste that would arrive as typed keys with line breaks, each one an
/// Enter, or that carries the bracket terminator: the user confirms first,
/// as Ghostty's `clipboard-paste-protection` does.
pub(in crate::desk) fn paste_needs_confirmation(bracketed: bool, text: &str) -> bool {
    text.contains("\x1b[201~") || (!bracketed && text.contains(['\n', '\r']))
}

impl Desk {
    /// A paste must never replace a held question or address a hidden pane.
    pub(in crate::desk) fn pastes_allowed(&self) -> bool {
        !self.switching_session()
            && self.active_composer().is_none()
            && self
                .modal()
                .is_none_or(|modal| modal.allows(Shortcut::Paste))
    }

    /// The user's paste into `terminal`. One that would type line breaks into
    /// a program without bracketed paste waits for confirmation.
    pub(in crate::desk) fn paste(&mut self, terminal: &ResourceId, text: &str) {
        if self.is_document(terminal) {
            return;
        }
        if text.is_empty() {
            return;
        }
        let Some(bracketed) = self.paste_bracketing(terminal) else {
            return;
        };
        if paste_needs_confirmation(bracketed, text) {
            self.pending = Some(Pending::Paste(terminal.clone(), text.to_owned()));
            return;
        }
        self.send_paste(terminal, text);
    }

    /// To the terminal it was meant for, wherever the keyboard went since.
    pub(in crate::desk) fn send_paste(&mut self, terminal: &ResourceId, text: &str) {
        #[cfg(feature = "line2")]
        if self.paste_into_two(text) {
            return;
        }
        if self.refuse_paste_while_switching() {
            return;
        }
        if self.connection.topology.is_some() && !self.lists(terminal) {
            self.say(NoticeKind::Error, "That pane closed; nothing was pasted.");
            return;
        }
        if let Err(why) = self.deliver_paste(terminal, text) {
            self.say(NoticeKind::Error, why);
        }
    }

    /// Paste as the user, remembering the receipt so a refused or unknown
    /// delivery reaches them. `Err` says why nothing was written: the
    /// terminal can't take input now, or the paste was refused outright
    /// (behind an unresolved one, say), which is never reported as sent.
    pub(in crate::desk) fn deliver_paste(
        &mut self,
        terminal: &ResourceId,
        text: &str,
    ) -> Result<(), &'static str> {
        use phux_client_core::input_replay::InputSubmission;
        if self.is_document(terminal) {
            return Err(PASTE_OFFLINE);
        }
        let Some(client) = self.connection.client.clone() else {
            return Err(PASTE_OFFLINE);
        };
        let epoch = self.connection.view_epoch;
        if let Some(wait) = self.waiting_on(terminal) {
            return wait.push_paste(&client, text, epoch);
        }
        match client.apply_user_paste_in_epoch(terminal, text, Some(epoch)) {
            InputSubmission::NotQueued => return Err(PASTE_OFFLINE),
            InputSubmission::Refused { .. } => {
                return Err("Paste refused; nothing was written.");
            }
            InputSubmission::QueuedRaw => {}
            InputSubmission::AwaitingReceipt { delivery_id } => {
                self.connection.pastes.insert(delivery_id);
            }
        }
        // Where it went, as typing does: a pane read back in history
        // returns to the live rows the paste lands on.
        self.stop_coast();
        self.follow_live(terminal);
        self.reclaim_fits();
        Ok(())
    }

    /// One acknowledged write resolved. Unknown is never retried: only the
    /// person can see whether it landed.
    pub(in crate::desk) fn paste_delivered(
        &mut self,
        delivery: u64,
        outcome: DeliveryOutcome,
    ) -> bool {
        if !self.connection.pastes.remove(&delivery) {
            return false;
        }
        match outcome {
            DeliveryOutcome::Delivered => return false,
            DeliveryOutcome::Refused => {
                self.say(NoticeKind::Error, "Paste refused; nothing was written.");
            }
            DeliveryOutcome::Unknown => self.say(
                NoticeKind::Error,
                "Paste may not have landed; look before pasting again.",
            ),
        }
        true
    }
}
