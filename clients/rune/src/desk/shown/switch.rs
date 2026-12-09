//! A switch between sessions as a person sees it: the chrome keeps naming
//! the session on screen until the new grid is ready, the keys typed in
//! between wait for the pane they were meant for, and a return lands on the
//! pane you left.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;

use super::super::Desk;
use crate::keys::Typed;

/// The most typed input a pending switch holds; past it a key is refused
/// with the alert sound rather than sent to the pane being left.
const HOLD_BYTES: usize = 256;

/// How long a switch that never arrived keeps its row tinted, in seconds.
const FAILED_FOR: f64 = 6.0;

#[derive(Default, Debug)]
pub(in crate::desk) struct Switch {
    /// Input typed while the window was switching to another session, for
    /// the pane it was switching to.
    held: Option<Held>,
    /// The pane each session last showed, by live session id.
    left: HashMap<u32, ResourceId>,
    /// The session the stage shows, and the clock when it began to.
    stage: Option<(u32, f64)>,
    /// Flips each time the sidebar's selection crosses into another
    /// session, so the pill fades there instead of sliding over every row
    /// between.
    parity: bool,
    /// The pane whose switch never arrived, and until when it says so.
    failed: Option<(ResourceId, f64)>,
    /// The session the pointer rests on, and since when.
    hover: Option<(String, f64)>,
}

/// How long the pointer rests on a session before its pane is asked for.
const DWELL: f64 = 0.08;

#[derive(Debug)]
struct Held {
    target: ResourceId,
    keys: Vec<Typed>,
    bytes: usize,
}

const fn weight(typed: &Typed) -> usize {
    match typed {
        Typed::Text(text) => text.len(),
        Typed::Key(_) => 1,
    }
}

impl Desk {
    /// The pane being switched to and its session, while one is wanted
    /// that is not yet on screen.
    pub fn pending_switch(&self) -> Option<(u32, ResourceId)> {
        let (target, _) = self.connection.wanted.as_ref()?;
        if self.shown_resource() == Some(target) {
            return None;
        }
        let topology = self.connection.topology.as_ref()?;
        let session = super::super::view_intent::resource_session(topology, target)?;
        Some((session, target.clone()))
    }

    /// Whether the window is on its way to another session's pane.
    pub(crate) fn switching_session(&self) -> bool {
        self.pending_switch()
            .is_some_and(|(session, _)| Some(session) != self.displayed_session())
    }

    /// What the sidebar selects: the pane being switched to, else the one
    /// on screen.
    pub fn selection_target(&self) -> Option<&ResourceId> {
        match &self.connection.wanted {
            Some((target, _)) if self.pending_switch().is_some() => Some(target),
            _ => self.shown_resource(),
        }
    }

    /// The sidebar selection's group: it changes whenever the selection
    /// crosses sessions, so the pill fades out and in rather than slides.
    pub(crate) const fn selection_parity(&self) -> bool {
        self.connection.opening.switch.parity
    }

    /// Note a selection about to move from `from` to `to`'s session.
    pub(in crate::desk) fn selection_moves(&mut self, to: &ResourceId) {
        let topology = self.connection.topology.as_ref();
        let session = |id: &ResourceId| {
            topology.and_then(|t| super::super::view_intent::resource_session(t, id))
        };
        let from = self.selection_target().and_then(session);
        if from != session(to) {
            self.connection.opening.switch.parity = !self.connection.opening.switch.parity;
        }
    }

    /// Keep `typed` for the pane a pending switch goes to. True when it was
    /// taken (held, or refused past the limit), so the pane being left gets
    /// nothing.
    pub(in crate::desk) fn hold_typed(&mut self, typed: &Typed) -> bool {
        if !self.switching_session() {
            return false;
        }
        let Some((_, target)) = self.pending_switch() else {
            return false;
        };
        // Another switch replaced the one these keys waited for.
        if (self.connection.opening.switch.held.as_ref()).is_some_and(|held| held.target != target)
        {
            self.connection.opening.switch.held = None;
            refuse();
        }
        let held = self
            .connection
            .opening
            .switch
            .held
            .get_or_insert_with(|| Held {
                target,
                keys: Vec::new(),
                bytes: 0,
            });
        if held.bytes + weight(typed) > HOLD_BYTES {
            refuse();
            return true;
        }
        held.bytes += weight(typed);
        held.keys.push(typed.clone());
        true
    }

    /// Input that reaches no terminal while a switch is pending: a paste or
    /// a dropped file is refused out loud rather than sent to the pane being
    /// left.
    pub(in crate::desk) fn refuse_while_switching(&self) -> bool {
        let switching = self.switching_session();
        if switching {
            refuse();
        }
        switching
    }

    /// Settle held input: sent in order once its pane is on screen, dropped
    /// with the alert sound once its switch failed or another replaced it.
    pub(in crate::desk) fn tend_held(&mut self) {
        let Some(held) = &self.connection.opening.switch.held else {
            return;
        };
        let pending = self.pending_switch().map(|(_, id)| id);
        if pending.as_ref() == Some(&held.target) {
            return;
        }
        let Some(held) = self.connection.opening.switch.held.take() else {
            return;
        };
        if self.shown_resource() != Some(&held.target) {
            refuse();
            return;
        }
        for typed in &held.keys {
            self.send_typed(typed);
        }
    }

    /// Remember where each session was left, and when the stage began
    /// showing another session.
    pub(in crate::desk) fn note_shown(&mut self) {
        let Some(shown) = self.shown_resource().cloned() else {
            return;
        };
        let Some(session) = self.displayed_session() else {
            return;
        };
        self.connection.opening.switch.left.insert(session, shown);
        let stage = &mut self.connection.opening.switch.stage;
        match *stage {
            Some((at, _)) if at == session => {}
            // The window's first session is no switch: it arrives as the
            // window does.
            None => *stage = Some((session, f64::NEG_INFINITY)),
            Some(_) => *stage = Some((session, self.clock)),
        }
    }

    /// The pane `session` was left on, while it still lists it.
    pub(in crate::desk) fn left_in(&self, session: u32) -> Option<&ResourceId> {
        let id = self.connection.opening.switch.left.get(&session)?;
        let topology = self.connection.topology.as_ref()?;
        (super::super::view_intent::resource_session(topology, id) == Some(session)).then_some(id)
    }

    /// The session the stage shows, and whether it began showing it in
    /// this very frame: a new session's panes then mount whole.
    pub(crate) fn stage_session(&self) -> Option<(u32, bool)> {
        let session = self.displayed_session()?;
        let landing = (self.connection.opening.switch.stage)
            .is_some_and(|(at, since)| at == session && since >= self.clock);
        Some((session, landing))
    }

    /// A switch to `target` that never arrived: the selection goes back to
    /// what is on screen and the row says why for a while.
    pub(in crate::desk) fn switch_failed(&mut self, target: &ResourceId) {
        let shown = self.shown_resource().cloned();
        if let Some(shown) = &shown {
            self.selection_moves(shown);
        }
        self.connection.wanted = None;
        // New panes and tabs go where the person is, not where they meant
        // to go: the connection selects the session on screen again.
        if let (Some(client), Some(shown)) = (self.connection.client.clone(), &shown) {
            self.select_wanted_session(&client, shown);
        }
        self.connection.opening.switch.failed = Some((target.clone(), self.clock + FAILED_FOR));
        self.tend_held();
    }

    /// Whether `id`'s switch failed a moment ago.
    pub fn switch_failed_for(&self, id: &ResourceId) -> bool {
        self.connection
            .opening
            .switch
            .failed
            .as_ref()
            .is_some_and(|(failed, until)| failed == id && self.clock < *until)
    }

    /// The pointer came onto session `name` (`over`) or left it. Resting
    /// there is the intent to open it ([`Self::prefetch_session`]).
    pub fn hover_session(&mut self, name: &str, over: bool, tx: &mut rune::Tx) {
        tx.live_only();
        let hover = &mut self.connection.opening.switch.hover;
        if over {
            *hover = Some((name.to_owned(), self.clock));
            tx.wake_after(std::time::Duration::from_secs_f64(DWELL));
        } else if hover.as_ref().is_some_and(|(at, _)| at == name) {
            *hover = None;
        }
    }

    /// Prefetch the session the pointer has rested on long enough.
    pub(in crate::desk) fn tend_hover(&mut self) {
        let rested = (self.connection.opening.switch.hover.as_ref())
            .is_some_and(|(_, since)| self.clock - since >= DWELL);
        if let Some((name, _)) = rested
            .then(|| self.connection.opening.switch.hover.take())
            .flatten()
        {
            self.prefetch_session(&name);
        }
    }

    /// A new choice clears the last failure's tint.
    pub(in crate::desk) fn forget_failed_switch(&mut self) {
        self.connection.opening.switch.failed = None;
    }
}

fn refuse() {
    crate::dock::play(&crate::alerts::Sound::Alert);
}

#[cfg(test)]
mod tests;
