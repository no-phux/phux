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
//!   (`Desk::reclaim_fits`).
//! - With no such sizer, a grid of another size means this window's size
//!   was lost, and it is sent again, once: the grid a size was sent over
//!   is remembered until another arrives, so a resize still on its way,
//!   or one the server declines, is not sent a second time.
//!
//! A pane is only ever fitted from a rect measured in the layout that is
//! on screen. What is remembered of a pane lasts only while the pane is
//! viewed, so one coming back on screen is measured again first. And a
//! poll that changes the layout runs before that layout is measured, so
//! its fit waits: each pane is sized as its new rect is reported, and the
//! ones whose rect did not move in the poll after.
//!
//! While the session's arrangement is known to exist but has not arrived,
//! the pane standing in for it is not sized: that would resize it to the
//! whole stage and back.

use std::collections::HashMap;
use std::time::Duration;

use phux_client_core::layout::LayoutNode;
use phux_client_runtime::Client;
use phux_protocol::ids::{ArrangementKey, ResourceId};
use rune::Tx;

use super::super::Desk;

/// The longest the panes' sizes wait for the session's arrangement. Past
/// it the pane shown alone is sized as it stands: an arrangement that
/// never comes must not leave it at another client's size.
pub(crate) const ARRANGEMENT_WAIT: f64 = 0.5;

/// The polls a changed layout takes to report its rects: the one that
/// changed it, and the one its layout pass reports after.
const MEASURING_POLLS: u8 = 2;

/// What the fits remember between polls, besides the sizes sent.
#[derive(Debug, Default)]
pub(crate) struct Converge {
    /// The live grid each pane's size was last sent over. While the pane
    /// still shows it, that size is on its way (or was declined).
    flying: HashMap<ResourceId, (u16, u16)>,
    /// The arrangement the fits wait for, and until when.
    awaited: Option<(ArrangementKey, f64)>,
    /// The layout the panes' rects were last known to be measured in.
    laid: Option<LayoutNode>,
    /// The polls left until that layout's rects have all been reported.
    /// Until then only a pane just measured has a rect to trust.
    measuring: u8,
}

/// Whether two layouts put the same panes in the same places, whatever
/// their splits' ratios: a divider on the move changes only those, and
/// its panes report their rects as it goes.
fn same_places(a: Option<&LayoutNode>, b: Option<&LayoutNode>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(LayoutNode::Leaf(a)), Some(LayoutNode::Leaf(b))) => a == b,
        (
            Some(LayoutNode::Split {
                dir: a_dir,
                left: a_left,
                right: a_right,
                ..
            }),
            Some(LayoutNode::Split {
                dir: b_dir,
                left: b_left,
                right: b_right,
                ..
            }),
        ) => {
            a_dir == b_dir
                && same_places(Some(a_left), Some(b_left))
                && same_places(Some(a_right), Some(b_right))
        }
        _ => false,
    }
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
        }
        lost
    }

    /// Whether `size`, already sent for `terminal`, has to be sent again:
    /// its live grid shows another size, no other live client is sizing
    /// the pane, and that grid is not the one this window's own resize is
    /// still replacing.
    pub(super) fn fit_lost(
        &mut self,
        client: &Client,
        terminal: &ResourceId,
        size: (u16, u16),
    ) -> bool {
        let Some(live) = self.live_grid(client, terminal) else {
            return false;
        };
        let driven = self.sized_by(terminal).is_some();
        let flying = &mut self.connection.pointer.resize.converge.flying;
        if live == size || driven {
            // Arrived, or someone else's to size now: nothing is in flight.
            flying.remove(terminal);
            return false;
        }
        flying.get(terminal) != Some(&live) && self.forget_lost_fit(terminal, live)
    }

    /// A size for `terminal` reached the server's queue: remember the grid
    /// it replaces.
    pub(super) fn fit_sent(&mut self, client: &Client, terminal: &ResourceId) {
        let live = self.live_grid(client, terminal);
        let flying = &mut self.connection.pointer.resize.converge.flying;
        match live {
            Some(live) => flying.insert(terminal.clone(), live),
            None => flying.remove(terminal),
        };
    }

    /// Drop what is remembered of every pane this window no longer views:
    /// the size sent, its rect and the grid in flight. A pane is only ever
    /// fitted from a rect measured in the layout that is on screen.
    pub(super) fn prune_fits(&mut self) {
        let connection = &mut self.connection;
        let shown = connection.shown.as_ref().map(|shown| &shown.resource);
        let wanted = connection.wanted.as_ref().map(|(id, _)| id);
        let popup = connection.popup.terminal();
        let others = &connection.others;
        let viewed =
            |id: &ResourceId| others.contains_key(id) || [shown, wanted, popup].contains(&Some(id));
        connection.fitted.retain(|id, _| viewed(id));
        connection.areas.retain(|id, _| viewed(id));
        connection.origins.retain(|id, _| viewed(id));
        let flying = &mut connection.pointer.resize.converge.flying;
        flying.retain(|id, _| viewed(id));
    }

    /// The poll's fit. A poll that moves panes about runs before the new
    /// layout is measured, and its rects are reported after the poll that
    /// follows: for those two polls only a pane just measured is fitted,
    /// and the third takes every rect as it then stands. A phone's pane
    /// fills its stage and is given that rect as it opens.
    pub(in crate::desk) fn fit_polled(&mut self) {
        if self.phone.is_none() {
            let layout = self.connection.layout.as_ref();
            let converge = &mut self.connection.pointer.resize.converge;
            if same_places(converge.laid.as_ref(), layout) {
                converge.measuring = converge.measuring.saturating_sub(1);
            } else {
                converge.laid = layout.cloned();
                converge.measuring = MEASURING_POLLS;
            }
            // The polls that end the wait must come, news or none.
            if let Some(waker) = (self.waker.as_ref()).filter(|_| converge.measuring > 0) {
                waker();
            }
        }
        self.fit();
    }

    /// Whether the panes' rects may predate the layout on screen, so only
    /// a pane just measured is to be fitted: the layout changed since the
    /// last poll, or its measuring pass is not over.
    pub(super) fn rects_predate_layout(&self) -> bool {
        let converge = &self.connection.pointer.resize.converge;
        let polled = converge.laid.is_some();
        self.phone.is_none()
            && (converge.measuring > 0
                || (polled
                    && !same_places(converge.laid.as_ref(), self.connection.layout.as_ref())))
    }

    /// Whether the panes' sizes wait: the session on screen has an
    /// arrangement the replica does not hold yet, so what shows is one
    /// pane standing in for it. Waits [`ARRANGEMENT_WAIT`] at most. A
    /// phone's pane fills its stage whatever the arrangement says.
    pub(super) fn fits_await_arrangement(&mut self, client: &Client) -> bool {
        let missing = (self.phone.is_none())
            .then(|| self.selected_entry(client)?.arrangement)
            .flatten()
            .filter(|key| client.with_control(|c| c.organization().arrangement(key).is_none()));
        let clock = self.clock;
        let awaited = &mut self.connection.pointer.resize.converge.awaited;
        let Some(key) = missing else {
            *awaited = None;
            return false;
        };
        if let Some((_, until)) = awaited.as_ref().filter(|(waited, _)| *waited == key) {
            return clock < *until;
        }
        *awaited = Some((key, clock + ARRANGEMENT_WAIT));
        // A layout callback runs after the poll and has no Tx: post another
        // frame so the poll arms the deadline.
        if let Some(waker) = &self.waker {
            waker();
        }
        true
    }

    /// Wake to size the pane standing in for an arrangement that did not
    /// come in time.
    pub(super) fn wake_arrangement(&self, tx: &mut Tx) {
        let awaited = &self.connection.pointer.resize.converge.awaited;
        if let Some(left) = awaited.as_ref().map(|(_, until)| until - self.clock)
            && left > 0.0
        {
            tx.wake_after(Duration::from_secs_f64(left));
        }
    }
}
