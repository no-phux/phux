//! Keep `UIKit`'s keyboard/layout round-trips off the PTY. Drawing and input
//! use the current layout immediately; only a changed grid proposal waits.
//!
//! A pane coming on screen is the opposite case: the stage it fills is
//! already settled, so its size goes out in the poll that shows it, before
//! its first layout (or the spring carrying a split to the stage) reports
//! one. Until the server's grid at that size arrives, the pane shows its
//! ground rather than the old grid clipped to the phone, so the first text
//! seen is already the phone's width, and that grid fades in. A switch
//! keeps its stand-in up over the pane meanwhile. A terminal still on its
//! way (a switch) has its size sent with its subscription where the server
//! takes one (`ATTACH_SIZE`: one screen, at the phone's width), else in the
//! poll after it, before any frame of it: its first frame comes back at the
//! phone's width, one round trip, not two.

use std::time::Duration;

use phux_client_runtime::Client;
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::super::input::Modal;
use super::super::{Desk, Fitted};

/// Quiet time after the last *grid* change, not the last layout callback.
const SETTLE: f64 = 0.12;

/// The longest an opened pane hides a grid of another size while its own
/// resize makes the round trip. Past it the old grid shows: a server that
/// keeps another client's size (a size lock) must not blank the pane.
const HOLD: f64 = 0.4;

/// How long the grid at its own size takes to fade in over a held pane's
/// ground.
const BRIGHTEN: f64 = 0.2;

/// The pane last shown and, while its resize is out, the grid it waits on.
#[derive(Debug, Clone, Default)]
pub(super) struct Open {
    shown: Option<ResourceId>,
    hold: Option<Hold>,
    /// A hold let go: until when its pane's grid fades in.
    brighten: Option<(ResourceId, f64)>,
    /// The terminal on its way whose stage size was sent ahead of it.
    sent: Option<ResourceId>,
    /// The first home choice already waited a frame for the stage.
    waited: bool,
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
    /// Nothing changes size under a sheet: the key bar leaving for it would
    /// redraw a full-screen program twice, there and back. The poll after it
    /// closes proposes whatever the stage is then.
    pub(in crate::desk) fn defer_phone_fit(&mut self, terminal: &ResourceId, size: Fitted) -> bool {
        let covered = self.modal().is_some_and(Modal::takes_pointer);
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        let previous = self.connection.fitted.get(terminal);
        if covered && previous.is_some() {
            phone.refit = None;
            return true;
        }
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
        let brighten = phone.open.brighten.as_ref().map(|(_, until)| *until);
        for at in refit.into_iter().chain(hold).chain(brighten) {
            let left = at - self.clock;
            if left > 0.0 {
                tx.wake_after(Duration::from_secs_f64(left));
            }
        }
        // A hold let go after the switch's clockwork ran this poll: the
        // stand-in over it goes in the next.
        if phone.swipe.switch.covered.is_some() && !self.switch_unsettled() {
            tx.wake_after(Duration::ZERO);
        }
    }

    /// A pane just came on screen: forget a size the live grid no longer
    /// shows (another client took it back), propose the stage's size now,
    /// and hold the old grid back while that size makes its round trip.
    /// True when what the pane draws changed: a hold let go.
    pub(in crate::desk) fn fit_opened_pane(&mut self, client: &Client) -> bool {
        self.fit_wanted_pane(client);
        let brightened = self.end_brighten();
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
                return self.release_hold(client) | brightened;
            };
            self.open_fit(terminal, live, stage);
        }
        if let Some(phone) = self.phone.as_mut() {
            phone.open.shown = shown;
        }
        self.release_hold(client) | brightened
    }

    /// A terminal asked for and not on screen yet: once its subscription
    /// is out, send its size on the stage ([`pane_area`]) after it, so the
    /// server's first frame of it is already the phone's. Once per terminal; its opening
    /// ([`Self::open_fit`]) keeps that size rather than sending it again.
    pub(in crate::desk) fn fit_wanted_pane(&mut self, client: &Client) {
        let Some(phone) = self.phone.as_ref() else {
            return;
        };
        let Some(terminal) = self.connection.wanted.as_ref().map(|(id, _)| id.clone()) else {
            return;
        };
        let ahead = phone.open.sent.as_ref() == Some(&terminal);
        if ahead || self.shown_resource() == Some(&terminal) {
            return;
        }
        let Some((size, cell)) = self.stage_fit(&terminal) else {
            return;
        };
        if send_size_ahead(client, &terminal, size, cell) {
            self.connection
                .fitted
                .insert(terminal.clone(), (size, cell));
            if let Some(phone) = self.phone.as_mut() {
                phone.open.sent = Some(terminal);
            }
        }
    }

    /// A terminal the phone is about to show: its next attach carries the
    /// stage's size, so a server that takes one (`ATTACH_SIZE`) sends its
    /// first screen at the phone's width rather than that screen and then
    /// another after the resize ([`Self::fit_wanted_pane`] then sends none).
    pub(in crate::desk) fn hint_phone_attach_size(&self, terminal: &ResourceId) {
        let (Some(client), Some((size, cell))) =
            (self.connection.client.as_ref(), self.stage_fit(terminal))
        else {
            return;
        };
        client.with_control(|control| control.set_attach_size(terminal, attach_size(size, cell)));
    }

    /// About to select `session` on a phone: the pane it will open there
    /// (`first`, else the one asked for or on screen when it is there, else
    /// the one [`Self::target`] picks) is hinted, so the session's `ATTACH`
    /// brings its first screen at the stage's size.
    pub(in crate::desk) fn hint_session_pane(
        &self,
        session: Option<u32>,
        first: Option<&ResourceId>,
    ) {
        let (Some(topology), Some(session)) = (self.connection.topology.as_ref(), session) else {
            return;
        };
        let there = |id: &&ResourceId| {
            topology
                .pane(id)
                .is_some_and(|pane| pane.session_id == session)
        };
        let asked = self.connection.wanted.as_ref().map(|(id, _)| id);
        let pane = [first, asked, self.shown_resource()]
            .into_iter()
            .flatten()
            .find(there)
            .cloned()
            .or_else(|| {
                crate::desk::sessions::default_pane(topology, session, |id| {
                    self.recently_closed(id)
                })
            });
        if let Some(pane) = pane {
            self.hint_phone_attach_size(&pane);
        }
    }

    /// A phone that has not measured its stage yet (it lays it out only once
    /// the inventory is in) holds the first home choice for one frame, so
    /// [`Self::hint_session_pane`] has a size to send with the attach, where
    /// the server takes one (`ATTACH_SIZE`). Once; true while it holds.
    pub(in crate::desk) fn phone_awaits_stage(&mut self, client: &Client) -> bool {
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        if phone.stage.iter().any(|side| *side > 0.0) || phone.open.waited {
            return false;
        }
        let sized = client.server().is_some_and(|server| {
            (server.features_ext2).contains(phux_protocol::caps::ServerFeatureExt2::AttachSize)
        });
        if !sized {
            return false;
        }
        phone.open.waited = true;
        // on_layout measures it after this poll: poll again then.
        if let Some(waker) = &self.waker {
            waker();
        }
        true
    }

    /// `terminal`'s size filling the phone's stage, and the cell size;
    /// `None` off a phone, before the stage is laid out, or for a document.
    fn stage_fit(&self, terminal: &ResourceId) -> Option<Fitted> {
        let area = pane_area(self.phone.as_ref()?.stage);
        if area[0] < 1.0 || area[1] < 1.0 || self.is_document(terminal) {
            return None;
        }
        let metrics = self.metrics();
        Some((metrics.fit(area), metrics.cell_px()))
    }

    /// A phone pane shown from the screen it already holds while that
    /// screen is sent again (a resync, a reconnect): its size goes out now
    /// rather than after the whole screen. False off a phone.
    pub(in crate::desk) fn phone_fit_ahead(
        &self,
        client: &Client,
        terminal: &ResourceId,
        (size, cell): Fitted,
    ) -> bool {
        self.phone.is_some() && send_size_ahead(client, terminal, size, cell)
    }

    /// A brightening pane is done: it draws as any pane again. True when
    /// one finished.
    fn end_brighten(&mut self) -> bool {
        let clock = self.clock;
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        phone
            .open
            .brighten
            .take_if(|(_, until)| clock >= *until)
            .is_some()
    }

    fn open_fit(&mut self, terminal: &ResourceId, live: (u16, u16), stage: [f32; 2]) {
        // A size sent ahead of the terminal stands: its frame may still be
        // on the way behind the first.
        let ahead = (self.phone.as_mut())
            .and_then(|phone| phone.open.sent.take_if(|sent| sent == terminal))
            .is_some();
        if !ahead && self.connection.fitted.get(terminal).map(|(size, _)| *size) != Some(live) {
            self.connection.fitted.remove(terminal);
        }
        // The focused pane fills the stage: its area before any layout of
        // the pane says so.
        let area = pane_area(stage);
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
        // A stand-in over it crosses to the grid itself as it goes.
        let brighten = (!left && !self.switch_covers())
            .then(|| (hold.terminal.clone(), self.clock + BRIGHTEN));
        if let Some(phone) = self.phone.as_mut() {
            phone.open.hold = None;
            phone.open.brighten = brighten;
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

    /// Whether `terminal`'s grid, held back until now, is fading in.
    pub fn phone_brightens(&self, terminal: &ResourceId) -> bool {
        self.phone
            .as_ref()
            .and_then(|phone| phone.open.brighten.as_ref())
            .is_some_and(|(held, until)| held == terminal && self.clock < *until)
    }

    /// Whether the terminal on screen is not yet drawn at its own size:
    /// its opening not fitted yet (before its first frame), or its grid
    /// held back while its size makes the round trip.
    pub(in crate::desk) fn phone_fitting_shown(&self) -> bool {
        let Some(phone) = self.phone.as_ref() else {
            return false;
        };
        let Some(shown) = (self.connection.shown.as_ref()).filter(|shown| shown.view.is_some())
        else {
            return false;
        };
        phone.open.shown.as_ref() != Some(&shown.resource)
            || phone
                .open
                .hold
                .as_ref()
                .is_some_and(|hold| hold.terminal == shown.resource && self.clock < hold.until)
    }
}

/// Queue `terminal`'s size right behind its subscription, ahead of the
/// readiness gate of an ordinary resize: that gate waits for the whole
/// first screen (scrollback included), which is what this size must come
/// before. On one ordered connection the server has the subscription
/// first. False when the terminal is not subscribed or on its way.
fn send_size_ahead(
    client: &Client,
    terminal: &ResourceId,
    size: (u16, u16),
    cell: (u16, u16),
) -> bool {
    client.with_control(|control| {
        if control.status() != phux_client_runtime::control::Status::Attached
            || !(control.terminal_is_admitted(terminal)
                || control.terminal_attach_pending(terminal))
        {
            return false;
        }
        control.set_local_cell_pixels(terminal, cell.0, cell.1);
        // Its attach, still on its way, already carries this size.
        if control.attach_sent_size(terminal) == Some(attach_size(size, cell)) {
            return true;
        }
        control.queue_frame(&phux_protocol::wire::frame::FrameKind::ResizeTerminal {
            terminal_id: terminal.clone(),
            cols: size.0,
            rows: size.1,
            cell_px: Some(cell),
        });
        true
    })
}

const fn attach_size(size: (u16, u16), cell: (u16, u16)) -> phux_protocol::wire::frame::AttachSize {
    phux_protocol::wire::frame::AttachSize {
        cols: size.0,
        rows: size.1,
        cell_px: Some(cell),
    }
}

/// A pane filling the phone's `stage`: the stage inside the grid's margins
/// (`ui::PHONE_PAD`). A size sent ahead of a pane and the one its opening
/// fits agree, so the pane arrives at its final size.
pub(crate) fn pane_area(stage: [f32; 2]) -> [f32; 2] {
    stage.map(|side| side - 2.0 * crate::ui::PHONE_PAD)
}
