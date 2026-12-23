//! The tab each slot shows in this window. Which tab of a slot shows is the
//! window's own choice, never written to the arrangement, and it is kept for
//! every session the window has shown: laying out another session cannot
//! take a choice away, only the slot or the session going does.

use std::collections::HashMap;

use phux_client_core::layout::ArrangementDoc;
use phux_client_runtime::Client;
use phux_protocol::ids::{ResourceId, SessionKey};

use crate::desk::Desk;

/// The tabs this window chose, by the session whose slots hold them.
#[derive(Debug, Default)]
pub(in crate::desk) struct SlotChoice {
    by_session: HashMap<SessionKey, Vec<ResourceId>>,
}

impl SlotChoice {
    /// Show `session`'s chosen tabs in `doc`, its arrangement.
    pub(super) fn show(&self, session: SessionKey, doc: &mut ArrangementDoc) {
        for tab in self.by_session.get(&session).into_iter().flatten() {
            doc.show_tab(tab);
        }
    }

    /// Choose `shown` in its slot, the keyboard's tab above all, drop the
    /// choices whose slot `doc` no longer has, and show the rest.
    fn choose(&mut self, session: SessionKey, doc: &mut ArrangementDoc, shown: &ResourceId) {
        let choice = self.by_session.entry(session).or_default();
        if let Some(slot) = doc.slot_of(shown) {
            choice.retain(|tab| !slot.strip.contains(tab));
            choice.push(shown.clone());
        }
        choice.retain(|tab| doc.slot_of(tab).is_some());
        if choice.is_empty() {
            self.by_session.remove(&session);
        }
        self.show(session, doc);
    }

    /// How many sessions hold a choice.
    #[cfg(test)]
    pub(super) fn sessions(&self) -> usize {
        self.by_session.len()
    }

    /// Keep only the choices of sessions `lives` still vouches for.
    fn forget_departed(&mut self, lives: impl Fn(&SessionKey) -> bool) {
        self.by_session.retain(|session, _| lives(session));
    }
}

impl Desk {
    /// Show each slot's tab this window chose, the keyboard's above all, and
    /// keep the slots for sizing and badging their tabs.
    pub(super) fn choose_slot_tabs(
        &mut self,
        session: SessionKey,
        doc: &mut ArrangementDoc,
        shown: &ResourceId,
    ) {
        self.connection.slot_choice.choose(session, doc, shown);
        self.connection.slots.clone_from(&doc.slots);
    }

    /// What this window holds for a session goes when the session does: its
    /// slot choices and its divider ratios.
    pub(super) fn forget_departed(&mut self, client: &Client) {
        self.forget_departed_geometry(client);
        let choice = &mut self.connection.slot_choice;
        if !choice.by_session.is_empty() {
            client.with_control(|control| {
                choice.forget_departed(|session| control.organization().session(session).is_some());
            });
        }
    }

    /// Show the next tab of the focused pane's slot, `step` places on.
    pub fn cycle_slot_tab(&mut self, step: isize) {
        let Some(shown) = self.shown_layout_owner().cloned() else {
            return;
        };
        let Some(slot) = self
            .connection
            .slots
            .iter()
            .find(|s| s.strip.contains(&shown))
        else {
            return;
        };
        let at = slot.strip.iter().position(|tab| *tab == shown).unwrap_or(0);
        let len = isize::try_from(slot.strip.len()).unwrap_or(1);
        let next = isize::try_from(at).unwrap_or(0) + step;
        let next = slot.strip[usize::try_from(next.rem_euclid(len)).unwrap_or(0)].clone();
        self.focus_pane(&next);
    }

    /// The area a hidden slot tab takes: its slot's, wherever it shows.
    pub(in crate::desk) fn slot_area(&self, terminal: &ResourceId) -> Option<[f32; 2]> {
        let slot = self
            .connection
            .slots
            .iter()
            .find(|s| s.strip.contains(terminal))?;
        self.connection.areas.get(slot.showing()).copied()
    }
}

#[cfg(test)]
mod tests;
