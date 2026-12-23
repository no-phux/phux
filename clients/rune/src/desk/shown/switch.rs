//! A switch between sessions as a person sees it: the chrome keeps naming
//! the session on screen until the new grid is ready, the keys typed in
//! between wait for the pane they were meant for, and a return lands on the
//! pane you left.

use std::collections::HashMap;

use phux_protocol::ids::ResourceId;

use super::super::{Desk, NoticeKind};
use crate::keys::Typed;

/// The most typed input a pending switch holds; past it a key is refused
/// with the alert sound rather than sent to the pane being left.
const HOLD_BYTES: usize = 256;

/// What a paste refused during a switch says.
pub(in crate::desk) const SWITCHING_PASTE: &str = "Switching sessions; nothing was pasted.";

/// How long a switch that never arrived keeps its row tinted, in seconds.
const FAILED_FOR: f64 = 6.0;

/// The least time a row's opening spinner shows once it has: a pane that
/// lands just after it appeared would otherwise blink it on and off.
const SPIN_AT_LEAST: f64 = 0.35;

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
    /// The pane whose opening spinner showed, and since when: it stays a
    /// moment even once the pane lands, so it never blinks.
    spun: Option<(ResourceId, f64)>,
    /// The session the pointer rests on, and the stream asked for ahead.
    ahead: prefetch::Ahead,
}

#[derive(Debug)]
struct Held {
    target: ResourceId,
    epoch: u64,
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
    /// that is not yet on screen, without cloning the target for readers
    /// that only compare it.
    fn pending(&self) -> Option<(u32, &ResourceId)> {
        let (target, _) = self.connection.wanted.as_ref()?;
        if self.shown_resource() == Some(target) {
            return None;
        }
        let topology = self.connection.topology.as_ref()?;
        let session = super::super::view_intent::resource_session(topology, target)?;
        Some((session, target))
    }

    /// The pane being switched to and its session, while one is wanted
    /// that is not yet on screen.
    pub fn pending_switch(&self) -> Option<(u32, ResourceId)> {
        self.pending()
            .map(|(session, target)| (session, target.clone()))
    }

    /// Whether the window is on its way to another session's pane.
    pub(crate) fn switching_session(&self) -> bool {
        self.pending()
            .is_some_and(|(session, _)| Some(session) != self.displayed_session())
    }

    /// [`Self::switching_session`], saying so: the connection selects the
    /// session being switched to already, so what opens now would be made in
    /// that one and written into the layout of the one on screen.
    pub(in crate::desk) fn between_sessions(&mut self) -> bool {
        let between = self.switching_session();
        if between {
            self.say(
                NoticeKind::Info,
                "Still opening the other session. Try again once it shows.",
            );
        }
        between
    }

    /// What the sidebar selects: the pane being switched to, else the one
    /// on screen.
    pub fn selection_target(&self) -> Option<&ResourceId> {
        self.pending()
            .map(|(_, target)| target)
            .or_else(|| self.shown_resource())
    }

    /// The sidebar selection's group: it changes whenever the selection
    /// crosses sessions, so the pill fades out and in rather than slides.
    pub(crate) const fn selection_parity(&self) -> bool {
        self.connection.opening.switch.parity
    }

    /// Note a selection about to move from `from` to `to`'s session.
    pub(in crate::desk) fn selection_moves(&mut self, to: &ResourceId) {
        // A second tap can return to the same destination before the next
        // poll. Retire the first switch's keys as soon as we leave it.
        if self
            .connection
            .opening
            .switch
            .held
            .take_if(|held| &held.target != to)
            .is_some()
        {
            refuse();
        }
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
        let Some((_, target)) = self.pending() else {
            return false;
        };
        let target = target.clone();
        // Another switch replaced the one these keys waited for.
        let epoch = self.connection.view_epoch;
        if (self.connection.opening.switch.held.as_ref())
            .is_some_and(|held| held.target != target || held.epoch != epoch)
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
                epoch,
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

    /// A paste or a dropped file while a switch is pending: it is meant
    /// for neither the pane being left nor one not yet on screen, so it is
    /// refused out loud. True when refused.
    pub(in crate::desk) fn refuse_paste_while_switching(&mut self) -> bool {
        let switching = self.switching_session() || self.switch_covers();
        if switching {
            refuse();
            self.say(super::super::NoticeKind::Error, SWITCHING_PASTE);
        }
        switching
    }

    /// Settle held input: sent in order once its pane is on screen, dropped
    /// with the alert sound once its switch failed or another replaced it.
    pub(in crate::desk) fn tend_held(&mut self) {
        let Some(held) = &self.connection.opening.switch.held else {
            return;
        };
        let current = held.epoch == self.connection.view_epoch;
        let still_pending = current && self.pending().is_some_and(|(_, id)| id == &held.target);
        if still_pending {
            return;
        }
        let Some(held) = self.connection.opening.switch.held.take() else {
            return;
        };
        if !current || self.shown_resource() != Some(&held.target) {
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
        // Remember the slot now. A native resource ID can later name a
        // conversation on a different terminal; it must not redirect a return.
        let Some(shown) = self.shown_layout_owner() else {
            return;
        };
        let Some(session) = self.displayed_session() else {
            return;
        };
        let changed = self.connection.opening.switch.left.get(&session) != Some(shown);
        let shown = changed.then(|| shown.clone());
        if let Some(shown) = shown {
            self.connection.opening.switch.left.insert(session, shown);
        }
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
        self.connection.opening.switch.spun = None;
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

    /// Whether the row of `id` says its pane is on its way: the pending
    /// switch to it has waited long enough to say so, or said so a moment
    /// ago (`SPIN_AT_LEAST`). The spinner stays until `Self::tend_spinner`
    /// lets it go, never on the clock alone: a view built at a later clock
    /// before then would swap it for the tile in a commit that asked for no
    /// motion, where the crossfade the tile comes back on needs one.
    pub fn switch_spinning(&self, id: &ResourceId) -> bool {
        let pending = self.pending().is_some_and(|(_, target)| target == id);
        (pending && self.opening_visible(id))
            || (self.connection.opening.switch.spun.as_ref()).is_some_and(|(spun, _)| spun == id)
    }

    /// Note when the pending switch's spinner first showed, and let it go
    /// once it has shown for long enough. True when it went this frame.
    pub(in crate::desk) fn tend_spinner(&mut self, tx: &mut rune::Tx) -> bool {
        let clock = self.clock;
        if let Some((_, id)) = self.pending()
            && self.opening_visible(id)
        {
            let already = self
                .connection
                .opening
                .switch
                .spun
                .as_ref()
                .is_some_and(|(spun, _)| spun == id);
            if !already {
                let target = id.clone();
                self.connection.opening.switch.spun = Some((target, clock));
            }
            return false;
        }
        let Some((_, since)) = self.connection.opening.switch.spun else {
            return false;
        };
        let end = since + SPIN_AT_LEAST;
        if clock < end {
            tx.wake_after(std::time::Duration::from_secs_f64(end - clock));
            return false;
        }
        self.connection.opening.switch.spun = None;
        // The tile comes back as the spinner fades, though no input moved it.
        tx.animated();
        true
    }

    /// A new choice clears the last failure's tint.
    pub(in crate::desk) fn forget_failed_switch(&mut self) {
        self.connection.opening.switch.failed = None;
    }
}

/// The alert sound for input a switch can't take.
#[cfg_attr(
    all(not(target_os = "macos"), not(test)),
    expect(
        clippy::missing_const_for_fn,
        reason = "only the Mac plays a sound; elsewhere `dock::play` is const"
    )
)]
fn refuse() {
    crate::dock::play(&crate::alerts::Sound::Alert);
}

mod prefetch;
#[cfg(test)]
mod tests;
