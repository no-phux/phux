//! Sizes that converge on what the server holds.
//!
//! A pane's size on the server is the last one any client sent, and
//! nothing restores it when that client leaves. A window that compared a
//! new size only with the last one it sent therefore never noticed: after
//! a phone or a nested terminal UI resized a pane and went away, its grid
//! stayed small in the corner of the pane until a key was pressed.
//!
//! So every fit compares the size it wants with the pane's live grid:
//!
//! - While another live client is the pane's sizer (`Desk::sized_by`) the
//!   size follows whoever is driving, and using this window takes it back
//!   (`Desk::reclaim_fits`). A pane coming on screen in a window that is
//!   not being used follows that client too (`Desk::fit_yields`).
//! - With no such sizer, a grid of another size means this window's size
//!   was lost, and the window in use sends it again, once
//!   (`Desk::takes_lost_size`): the grid a size was sent over is
//!   remembered until another arrives, so a resize still on its way, or
//!   one the server declines, is not sent a second time. Any other window
//!   waits until it is used, so the size goes back to the person and not
//!   to whichever idle client's packet lands last.
//!
//! A pane is only ever fitted from a rect measured in the layout that is
//! on screen (`frame::measure`). What is remembered of a pane lasts only
//! while the layout holds it, so one coming back on screen is measured
//! again first.
//!
//! Only panes on screen are sized. The panes of a tab this window does
//! not show have no rect here, and working one out would be a second
//! layout engine beside the one that draws: they keep whatever size they
//! were last given (a nested terminal UI sizes every tab) and are sized,
//! with no input, as their tab comes on screen and is measured.
//!
//! While the session's arrangement is not known yet, the pane standing in
//! for it is not sized (`frame::awaited`): that would resize it to the
//! whole stage and back.

use std::collections::{HashMap, HashSet};

use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;

use super::super::Desk;

/// How long after a touch a phone counts as in use. A desktop window is
/// in use while it has the keyboard; a phone in the foreground may be
/// lying on the desk.
const IN_USE_FOR: f64 = 30.0;

/// What the fits remember between polls, besides the sizes sent.
#[derive(Debug, Default)]
pub(crate) struct Converge {
    /// The live grid each pane's size was last sent over. While the pane
    /// still shows it, that size is on its way (or was declined).
    flying: HashMap<ResourceId, (u16, u16)>,
    /// The panes whose size this window is taking back: forgotten as lost
    /// and not sent again yet.
    taking: HashSet<ResourceId>,
    /// When this window was last used, on the app clock.
    used: Option<f64>,
    /// Whether this server has ever named a pane's sizer, this window
    /// included. One that never does keeps no such records.
    told: bool,
    /// The arrangement the fits wait for (`frame::awaited`).
    pub(super) awaited: super::awaited::Awaited,
    /// Which rects are of the layout on screen (`frame::measure`).
    pub(super) measure: super::measure::Measure,
}

impl Desk {
    /// The size of `terminal`'s grid as the server last sent it.
    pub(in crate::desk) fn live_grid(
        &self,
        client: &Client,
        terminal: &ResourceId,
    ) -> Option<(u16, u16)> {
        let frame = client.acquire_view(self.view_of(terminal)?)?;
        Some((frame.cols, frame.rows))
    }

    /// Forget the size sent for `terminal` when its `live` grid no longer
    /// shows it, so the next fit sends one again. True when it forgot.
    /// The one rule behind a pane opening on a phone, a window being used,
    /// and a fit that finds its size lost.
    pub(in crate::desk) fn forget_lost_fit(
        &mut self,
        terminal: &ResourceId,
        live: (u16, u16),
    ) -> bool {
        let lost = (self.connection.fitted.get(terminal)).is_some_and(|(size, _)| *size != live);
        if lost {
            self.connection.fitted.remove(terminal);
            let converge = &mut self.connection.pointer.resize.converge;
            converge.taking.insert(terminal.clone());
        }
        lost
    }

    /// This window was used: a key, a paste, the keyboard coming to it, a
    /// pane opened on a phone.
    pub(in crate::desk) const fn note_use(&mut self) {
        self.connection.pointer.resize.converge.used = Some(self.clock);
    }

    /// Whether this window is the one in use: it has the keyboard, and on
    /// a phone it was also touched within [`IN_USE_FOR`].
    pub(in crate::desk) fn in_use(&self) -> bool {
        let used = self.connection.pointer.resize.converge.used;
        let fresh = used.is_some_and(|at| self.clock - at < IN_USE_FOR);
        self.focused && (self.phone.is_none() || fresh)
    }

    /// Whether this window sends a lost size again with no input: it is
    /// the one in use, on a server that says who sizes a pane. Without
    /// those records a size that was lost looks the same as one another
    /// live client is driving, and two windows would send theirs in turn
    /// for ever; any other window waits until it is used. No capability
    /// names the records, so the server is known by having sent one.
    fn takes_lost_size(&self) -> bool {
        self.connection.pointer.resize.converge.told && self.in_use()
    }

    /// A server that names sizers, as one that has sent a record is.
    #[cfg(test)]
    pub(crate) const fn sizers_named(&mut self) {
        self.connection.pointer.resize.converge.told = true;
    }

    /// Note whether the server names a sizer for `terminal`, whoever it is.
    fn note_sizer(&mut self, terminal: &ResourceId) {
        let topology = self.connection.topology.as_ref();
        let named = topology
            .and_then(|topology| topology.pane(terminal))
            .is_some_and(|pane| pane.sized_by.is_some());
        self.connection.pointer.resize.converge.told |= named;
    }

    /// Whether `size`, already sent for `terminal`, has to be sent again:
    /// its live grid shows another size, no other live client is sizing
    /// the pane, that grid is not the one this window's own resize is
    /// still replacing, and this window is the one to take it back.
    pub(super) fn fit_lost(
        &mut self,
        client: &Client,
        terminal: &ResourceId,
        size: (u16, u16),
    ) -> bool {
        let Some(live) = self.live_grid(client, terminal) else {
            return false;
        };
        self.note_sizer(terminal);
        let driven = self.sized_by(terminal).is_some();
        let flying = &mut self.connection.pointer.resize.converge.flying;
        if live == size || driven {
            // Arrived, or someone else's to size now: nothing is in flight.
            flying.remove(terminal);
            return false;
        }
        if flying.get(terminal) == Some(&live) {
            return false;
        }
        self.takes_lost_size() && self.forget_lost_fit(terminal, live)
    }

    /// Whether `terminal`, new on screen with nothing sent for it, is left
    /// at the size another live client is driving it at: `fit` is then
    /// remembered unsent, and using the window, or that client leaving,
    /// sends it. A phone's pane comes on screen because the phone was
    /// used, so it takes its size; so does a window just back from its
    /// terminal UI, whose nested client may not have left yet.
    pub(super) fn fit_yields(
        &mut self,
        client: &Client,
        terminal: &ResourceId,
        fit: ((u16, u16), (u16, u16)),
    ) -> bool {
        let taking = &self.connection.pointer.resize.converge.taking;
        let new = !self.connection.fitted.contains_key(terminal) && !taking.contains(terminal);
        let yields = new
            && !self.bare_takes_sizes()
            && self.phone.is_none()
            && self.sized_by(terminal).is_some()
            && self.live_grid(client, terminal).is_some();
        if yields {
            self.connection.fitted.insert(terminal.clone(), fit);
        }
        yields
    }

    /// A size for `terminal` reached the server's queue: remember the grid
    /// it replaces.
    pub(super) fn fit_sent(&mut self, client: &Client, terminal: &ResourceId) {
        let live = self.live_grid(client, terminal);
        let converge = &mut self.connection.pointer.resize.converge;
        converge.taking.remove(terminal);
        match live {
            Some(live) => converge.flying.insert(terminal.clone(), live),
            None => converge.flying.remove(terminal),
        };
    }

    /// Drop what is remembered of every pane that left the screen: the
    /// size sent, its rect and the grid in flight. A pane the layout holds
    /// keeps its rect while its view is still on its way: its card is
    /// mounted and measured once, and is not reported again when the view
    /// arrives.
    pub(super) fn prune_fits(&mut self) {
        let laid = self.retained_views();
        let connection = &mut self.connection;
        let shown = connection.shown.as_ref().map(|shown| &shown.resource);
        let wanted = connection.wanted.as_ref().map(|(id, _)| id);
        let popup = connection.popup.terminal();
        let others = &connection.others;
        let viewed = |id: &ResourceId| {
            others.contains_key(id)
                || laid.contains(id)
                || [shown, wanted, popup].contains(&Some(id))
        };
        connection.fitted.retain(|id, _| viewed(id));
        connection.areas.retain(|id, _| viewed(id));
        connection.origins.retain(|id, _| viewed(id));
        let converge = &mut connection.pointer.resize.converge;
        converge.flying.retain(|id, _| viewed(id));
        converge.taking.retain(|id| viewed(id));
    }
}
