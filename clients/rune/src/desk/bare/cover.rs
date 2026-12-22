//! What the scene's cover waits for: the switch it hides has landed, and
//! every pane it will uncover is drawn at the size the window fits it to.
//! Without the wait the cover would lift on grids still at the sizes the
//! other side of the switch gave them, and they would snap a moment later.

use std::hash::{Hash, Hasher};

use phux_client_runtime::Client;
use phux_client_runtime::control::Status;
use phux_protocol::ids::ResourceId;

use super::State;
use crate::desk::Desk;

impl Desk {
    /// Whether a switch has landed, for the scene that covers it. In: the
    /// terminal UI's pane is on screen with a frame at the size the window
    /// fitted it, so it is never shown at another. Out: the window is back,
    /// and the panes it shows are at the sizes it fits them to, not the
    /// ones the nested terminal UI left them at. A switch that was refused,
    /// or left before it happened, has landed too.
    pub(crate) fn bare_settled(&self, entering: bool) -> bool {
        let Some(client) = self.connection.client.as_deref() else {
            return entering && self.bare.is_none();
        };
        let Some(bare) = &self.bare else {
            return entering || self.bare_home_fitted(client);
        };
        entering
            && bare.state == State::Shown
            && (self.shown_resource()).is_some_and(|pane| self.pane_fitted(client, pane, true))
    }

    /// The panes the window lays out: the shown one, and those beside it.
    fn bare_on_screen(&self) -> impl Iterator<Item = &ResourceId> {
        (self.shown_resource().into_iter()).chain(self.connection.others.keys())
    }

    /// Whether the session the window came back to is ready to be seen:
    /// its pane is drawn, and every pane on screen is fitted.
    fn bare_home_fitted(&self, client: &Client) -> bool {
        let Some(shown) = self.shown_resource() else {
            return false;
        };
        if self.connection.status != Status::Attached {
            // Nothing can be sized while the connection is down.
            return self.live_grid(client, shown).is_some();
        }
        self.bare_on_screen()
            .all(|pane| self.pane_fitted(client, pane, pane == shown))
    }

    /// Whether `pane`'s grid is the size the window fits its area to. A
    /// pane another client sizes never will be, and is not waited for; nor
    /// is one with nothing drawn yet, unless it `must` be, nor one the
    /// window has no area for. A document has no grid to wait for. A
    /// window just back from its terminal UI takes its panes' sizes, so
    /// the nested client still on its way out is not another sizer.
    fn pane_fitted(&self, client: &Client, pane: &ResourceId, must: bool) -> bool {
        if self.is_document(pane) {
            return true;
        }
        let Some(live) = self.live_grid(client, pane) else {
            return !must;
        };
        if !self.bare_takes_sizes() && self.sized_by(pane).is_some() {
            return true;
        }
        let area = self.pane_area(pane).or_else(|| self.slot_area(pane));
        area.map_or(!must, |area| self.metrics().fit(area) == live)
    }

    /// What [`Self::bare_settled`] reads, folded into one number. The
    /// panes are measured by the layout, after the poll that asks; a poll
    /// that finds this changed looks once more when the layout has run,
    /// and one that finds it the same has nothing new to wait for.
    pub(crate) fn bare_cover_mark(&self) -> u64 {
        let mut mark = std::hash::DefaultHasher::new();
        self.bare.as_ref().map(|bare| bare.state).hash(&mut mark);
        let client = self.connection.client.as_deref();
        for pane in self.bare_on_screen() {
            pane.hash(&mut mark);
            client
                .and_then(|client| self.live_grid(client, pane))
                .hash(&mut mark);
            let [w, h] = self.pane_area(pane).unwrap_or_default();
            (w.to_bits(), h.to_bits()).hash(&mut mark);
            self.sized_by(pane).is_some().hash(&mut mark);
        }
        mark.finish()
    }
}
