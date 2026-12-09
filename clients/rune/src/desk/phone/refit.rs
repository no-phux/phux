//! Keep `UIKit`'s keyboard/layout round-trips off the PTY. Drawing and input
//! use the current layout immediately; only a changed grid proposal waits.
//!
//! A pane coming on screen is the opposite case: the stage it fills is
//! already settled, so its size goes out in the poll that shows it, before
//! its first layout (or the spring carrying a split to the stage) reports
//! one. Until the server's grid at that size arrives, the pane shows its
//! ground rather than the old grid clipped to the phone, so the first text
//! seen is already the phone's width.

use std::time::Duration;

use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::super::{Desk, Fitted};

/// Quiet time after the last *grid* change, not the last layout callback.
const SETTLE: f64 = 0.12;

/// The longest an opened pane hides a grid of another size while its own
/// resize makes the round trip. Past it the old grid shows: a server that
/// keeps another client's size (a size lock) must not blank the pane.
const HOLD: f64 = 0.4;

/// The pane last shown and, while its resize is out, the grid it waits on.
#[derive(Debug, Clone, Default)]
pub(super) struct Open {
    shown: Option<ResourceId>,
    hold: Option<Hold>,
}

#[derive(Debug, Clone)]
struct Hold {
    terminal: ResourceId,
    size: (u16, u16),
    until: f64,
}

#[derive(Debug, Clone)]
pub(super) struct Refit {
    terminal: ResourceId,
    size: Fitted,
    after: f64,
}

impl Desk {
    /// A native surface changed before Rune has laid it out. Restart the
    /// wait on poll's fresh clock, before it can release an old proposal.
    pub(crate) fn phone_viewport_changed(&mut self) {
        // Keep the measurement: pixel rounding, sub-half-point changes and
        // scale-only changes need not deliver another on_layout callback.
        if let Some(phone) = self.phone.as_mut() {
            phone.refit = None;
        }
    }

    /// First fits are immediate. A changed proposal waits until the phone's
    /// viewport settles; returning to the last sent size cancels the wait.
    pub(in crate::desk) fn defer_phone_fit(&mut self, terminal: &ResourceId, size: Fitted) -> bool {
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let previous = self.connection.fitted.get(terminal);
        if previous.is_none() || previous == Some(&size) {
            phone.refit = None;
            return false;
        }
        if let Some(refit) = &phone.refit
            && &refit.terminal == terminal
            && refit.size == size
        {
            return self.clock < refit.after;
        }
        phone.refit = Some(Refit {
            terminal: terminal.clone(),
            size,
            after: self.clock + SETTLE,
        });
        // on_layout runs after poll and has no Tx. Post another frame so
        // poll arms the deadline even when nothing else is animating.
        if let Some(waker) = &self.waker {
            waker();
        }
        true
    }

    pub(in crate::desk) fn wake_phone_fit(&self, tx: &mut Tx) {
        let Some(phone) = self.phone.as_ref() else {
            return;
        };
        let refit = phone.refit.as_ref().map(|refit| refit.after);
        let hold = phone.open.hold.as_ref().map(|hold| hold.until);
        for at in refit.into_iter().chain(hold) {
            let left = at - self.clock;
            if left > 0.0 {
                tx.wake_after(Duration::from_secs_f64(left));
            }
        }
    }

    /// A pane just came on screen: forget a size the live grid no longer
    /// shows (another client took it back), propose the stage's size now,
    /// and hold the old grid back while that size makes its round trip.
    /// True when what the pane draws changed: a hold let go.
    pub(in crate::desk) fn fit_opened_pane(&mut self, client: &Client) -> bool {
        let Some(phone) = self.phone.as_ref() else {
            return false;
        };
        let shown = (self.connection.shown.as_ref())
            .filter(|shown| shown.view.is_some())
            .map(|shown| shown.resource.clone());
        let stage = phone.stage;
        if phone.open.shown != shown
            && let Some(terminal) = shown.as_ref()
        {
            // Before its first frame there is nothing to compare or resize:
            // the next poll tries again.
            let Some(live) = self.live_grid(client, terminal) else {
                return self.release_hold(client);
            };
            self.open_fit(terminal, live, stage);
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.open.shown = shown;
        }
        self.release_hold(client)
    }

    fn open_fit(&mut self, terminal: &ResourceId, live: (u16, u16), stage: [f32; 2]) {
        if self.connection.fitted.get(terminal).map(|(size, _)| *size) != Some(live) {
            self.connection.fitted.remove(terminal);
        }
        // The focused pane fills the stage, so the stage inside its margins
        // is its area before any layout of the pane says so.
        let area = stage.map(|side| side - 2.0 * crate::ui::PHONE_PAD);
        if area[0] >= 1.0 && area[1] >= 1.0 {
            self.connection.areas.insert(terminal.clone(), area);
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.refit = None;
        }
        self.fit();
        let size = self.connection.fitted.get(terminal).map(|(size, _)| *size);
        let hold = size.filter(|size| *size != live).map(|size| Hold {
            terminal: terminal.clone(),
            size,
            until: self.clock + HOLD,
        });
        if let Some(phone) = self.phone.as_mut() {
            phone.open.hold = hold;
        }
    }

    /// Let go of the hold once its grid arrives, its pane leaves, or it has
    /// waited long enough. True when it let go.
    fn release_hold(&mut self, client: &Client) -> bool {
        let Some(hold) = self
            .phone
            .as_ref()
            .and_then(|phone| phone.open.hold.as_ref())
        else {
            return false;
        };
        let arrived = self.live_grid(client, &hold.terminal) == Some(hold.size);
        let left = self.shown_resource() != Some(&hold.terminal);
        // A later size (the keyboard moved) may come back instead.
        let superseded = self
            .connection
            .fitted
            .get(&hold.terminal)
            .map(|(size, _)| *size)
            != Some(hold.size);
        if !arrived && !left && !superseded && self.clock < hold.until {
            return false;
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.open.hold = None;
        }
        true
    }

    fn live_grid(&self, client: &Client, terminal: &ResourceId) -> Option<(u16, u16)> {
        let frame = client.acquire_view(self.view_of(terminal)?)?;
        Some((frame.cols, frame.rows))
    }

    /// Whether `terminal`'s grid of `size` waits off screen: its pane just
    /// opened and the size it asked for has not come back yet.
    pub fn phone_holds_grid(&self, terminal: &ResourceId, size: (u16, u16)) -> bool {
        self.phone
            .as_ref()
            .and_then(|phone| phone.open.hold.as_ref())
            .is_some_and(|hold| {
                &hold.terminal == terminal && hold.size != size && self.clock < hold.until
            })
    }
}
