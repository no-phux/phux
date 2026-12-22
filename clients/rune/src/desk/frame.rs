//! The shown terminal's frame: its size, the drawn receipt that clears a
//! delivery fence, and the cursor's blink.

use std::sync::Arc;
use std::time::Duration;

use phux_client_runtime::control::Status;
use phux_client_runtime::publication::GridFrame;
use phux_client_runtime::{Client, ViewId};
use phux_protocol::ids::ResourceId;
use rune::Tx;

use super::{Desk, Painted};

/// How long the title bar shows the terminal's size after it changes.
const SIZE_GLANCE: f64 = 1.2;

/// The shown terminal's grid size as last seen, until when (app clock)
/// the title bar shows it after a window resize, and whether it did.
#[derive(Debug, Default)]
pub(super) struct SizeGlance {
    seen: Option<(u16, u16)>,
    until: f64,
    shown: bool,
}

/// A blinking cursor's phase and the opacity it draws at.
#[derive(Debug)]
pub(crate) struct Blink {
    /// When typing last restarted the blink (app clock seconds).
    since: f64,
    /// The cursor's opacity, published to its element without a rebuild:
    /// it fades between phases (`grid::caret`).
    glow: rune::Live<f32>,
}

impl Default for Blink {
    fn default() -> Self {
        Self {
            since: 0.0,
            glow: rune::Live::new(1.0),
        }
    }
}

impl Blink {
    /// The cursor's opacity, fading on `t`'s fade curve, or flipping under
    /// Reduce Motion.
    pub(crate) fn glow(&self, t: &crate::ui::Tokens) -> rune::live::Binding<f32> {
        crate::ui::motion::caret(&self.glow, t)
    }
}

impl Desk {
    /// Ghostty's cursor blink: 600 ms phases (`[rune] cursor-blink` sets
    /// another, or none) while the window has focus and the program asked
    /// for a blinking cursor, restarting on typing. Wakes
    /// only for the next flip. The caret fades through its live opacity
    /// with no rebuild; true only when the flip changes a grid on screen
    /// (text that blinks, `grid::blink_phase`).
    /// A connection that is down holds the cursor steady: a blink would make
    /// a screen that has stopped look alive, and redraw it for nothing.
    pub(crate) fn blink(&mut self, client: &Client, tx: &mut Tx) -> bool {
        let phase = self.settings.terminal.blink_phase();
        let blinking = self.focused
            && phase.is_some()
            && self.link_is_up()
            && self
                .keyboard()
                .and_then(|(_, view)| client.acquire_view(view?))
                .is_some_and(|f| f.cursor.blinking && f.cursor.visible);
        let on = match phase.filter(|_| blinking) {
            Some(phase) => {
                let elapsed = (self.clock - self.blink.since).max(0.0);
                let into = elapsed % (2.0 * phase);
                let next = if into < phase {
                    phase - into
                } else {
                    2.0 * phase - into
                };
                tx.wake_after(Duration::from_secs_f64(next.max(0.01)));
                into < phase
            }
            None => true,
        };
        let flipped = on != self.blink_on;
        let was = self.blink_on;
        self.blink_on = on;
        self.blink.glow.set(if on { 1.0 } else { 0.0 });
        let redraw = flipped && self.grids_blink(client, was, on);
        if redraw {
            self.generation += 1;
        }
        redraw
    }

    /// Whether a grid on screen draws differently in phase `on` than `was`.
    fn grids_blink(&self, client: &Client, was: bool, on: bool) -> bool {
        let shown = self.connection.shown.as_ref().and_then(|s| s.view);
        let others = self.connection.others.values().copied();
        std::iter::once(shown)
            .chain(others)
            .flatten()
            .filter_map(|view| client.acquire_view(view))
            .any(|f| crate::grid::blink_phase(&f, was) != crate::grid::blink_phase(&f, on))
    }

    /// The terminal's size shows in the title bar only while the window is
    /// resized, as Ghostty's resize overlay does: for [`SIZE_GLANCE`]
    /// seconds after the last change, never at rest or for a launch's fit.
    /// Remembers the grid it shows and wakes to hide it.
    pub(super) fn glance_size(&mut self, client: &Client, tx: &mut Tx) -> bool {
        let size = self
            .connection
            .shown
            .as_ref()
            .and_then(|shown| client.acquire_view(shown.view?))
            .map(|frame| (frame.cols, frame.rows));
        let changed = size.is_some() && size != self.size.seen;
        if size.is_some() {
            self.size.seen = size;
        }
        if self.size_glance().is_some() {
            tx.wake_after(Duration::from_secs_f64(
                (self.size.until - self.clock).max(0.01),
            ));
        }
        let shown = self.size_glance().is_some();
        let flipped = shown != self.size.shown;
        self.size.shown = shown;
        (changed && shown) || flipped
    }

    /// The window changed size: show the terminal's size for a moment.
    pub(crate) fn glance_resize(&mut self) {
        self.size.until = self.clock + SIZE_GLANCE;
    }

    /// The grid size to show in the title bar, while a resize is fresh.
    pub fn size_glance(&self) -> Option<(u16, u16)> {
        self.size.seen.filter(|_| self.clock < self.size.until)
    }

    /// The shown terminal's grid size as last seen.
    pub const fn last_size(&self) -> Option<(u16, u16)> {
        self.size.seen
    }

    /// Typing shows the cursor and restarts its blink.
    pub(crate) fn restart_blink(&mut self) {
        self.blink.since = self.clock;
        self.blink_on = true;
        // Solid at once, not faded back in: the cursor follows the typing.
        self.blink.glow.snap(1.0);
    }

    /// A pane's grid area in points, from its last layout.
    pub fn pane_area(&self, terminal: &ResourceId) -> Option<[f32; 2]> {
        self.connection.areas.get(terminal).copied()
    }

    /// Output that arrived below a pane scrolled into history.
    pub fn unread_rows(&self, terminal: &ResourceId) -> u64 {
        let info = self
            .connection
            .client
            .as_ref()
            .and_then(|c| c.engine().zip(self.view_of(terminal)))
            .and_then(|(engine, view)| engine.view_replica_info(view).ok());
        info.and_then(|i| i.history).map_or(0, |h| h.unread_rows)
    }

    /// A pane's grid moved or resized: `[x, y, w, h]` in window points.
    pub fn laid_out(&mut self, terminal: ResourceId, [x, y, w, h]: [f32; 4]) {
        if self.phone.is_some()
            && self
                .connection
                .shown
                .as_ref()
                .is_none_or(|s| s.resource != terminal)
        {
            return;
        }
        self.connection.origins.insert(terminal.clone(), [x, y]);
        self.connection.areas.insert(terminal.clone(), [w, h]);
        self.fit_panes(Some(terminal));
    }

    /// Propose every pane's size from its grid area. The runtime refuses it
    /// for observers and before a terminal is ready; a later drain retries.
    /// While the window or a divider is on the move, a changed size waits
    /// for the throttle (`frame::coalesce`).
    pub(super) fn fit(&mut self) {
        self.fit_panes(None);
    }

    /// [`Self::fit`], from the layout that just `measured` a pane, if one
    /// did: only rects of the layout on screen are used (`frame::measure`).
    fn fit_panes(&mut self, measured: Option<ResourceId>) {
        self.resize_begin();
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        self.prune_fits();
        let mut on_screen = if self.fits_await_arrangement(&client) {
            Vec::new()
        } else {
            self.measured_panes(measured)
        };
        on_screen.extend(self.connection.popup.terminal().cloned());
        let metrics = self.metrics();
        let cell = metrics.cell_px();
        let held = self.resize_held();
        for terminal in on_screen {
            self.fit_terminal(&client, terminal, (&metrics, cell), held);
        }
    }

    /// The panes of the layout a fit sizes: every one on a desktop, the
    /// one filling the stage on a phone.
    fn fitted_panes(&self) -> Vec<ResourceId> {
        let mut panes: Vec<ResourceId> = if self.phone.is_some() {
            Vec::new()
        } else {
            self.connection.others.keys().cloned().collect()
        };
        panes.extend(self.shown_resource().cloned());
        panes
    }

    /// Using this window takes back panes another client resized (a phone,
    /// say), as typing on the phone does: the size follows whoever is
    /// driving. A fit the live grid no longer shows is forgotten and re-sent.
    pub(super) fn reclaim_fits(&mut self) {
        self.note_use();
        let Some(client) = self.connection.client.clone() else {
            return;
        };
        let fitted: Vec<ResourceId> = self.connection.fitted.keys().cloned().collect();
        let mut lost = false;
        for terminal in fitted {
            if let Some(live) = self.live_grid(&client, &terminal) {
                lost |= self.forget_lost_fit(&terminal, live);
            }
        }
        if lost {
            self.fit();
        }
    }

    fn fit_terminal(
        &mut self,
        client: &Client,
        terminal: ResourceId,
        (metrics, cell): (&crate::grid::Metrics, (u16, u16)),
        held: bool,
    ) {
        if self.view_of(&terminal).is_none() || self.bare_holds_fit(&terminal) {
            return;
        }
        let area = self.connection.areas.get(&terminal).copied();
        let Some(area) = area.or_else(|| self.slot_area(&terminal)) else {
            return;
        };
        if area[0] < 1.0 || area[1] < 1.0 {
            return;
        }
        let size = metrics.fit(area);
        if self.defer_phone_fit(&terminal, (size, cell)) {
            return;
        }
        let sent = self.connection.fitted.get(&terminal) == Some(&(size, cell));
        if sent && !self.fit_lost(client, &terminal, size) {
            return;
        }
        if !sent && self.fit_yields(client, &terminal, (size, cell)) {
            return;
        }
        if held {
            self.resize_owed();
            return;
        }
        let outcome = client.with_control(|control| {
            control.resize_terminal_with_cell(&terminal, size.0.into(), size.1.into(), Some(cell))
        });
        let ahead = outcome == phux_client_runtime::control::TerminalResizeOutcome::NotReady
            && self.phone_fit_ahead(client, &terminal, (size, cell));
        if ahead || outcome == phux_client_runtime::control::TerminalResizeOutcome::Queued {
            self.fit_sent(client, &terminal);
            self.connection.fitted.insert(terminal, (size, cell));
            self.resize_sent();
        }
    }

    /// Clear the delivery fence of the frame Rune just drew, only when that
    /// exact publication is still current on the same connection. This is
    /// a next-frame receipt; it never clears a newer fence.
    pub fn drawn(&self) {
        let Some(painted) = self.connection.painted.take() else {
            return;
        };
        let Some(client) = &self.connection.client else {
            return;
        };
        let _ = client.acknowledge_presentation(&painted.evidence, true, true);
    }

    /// Note the frame a view build is about to paint, when it can clear a
    /// fence: attached, and at the live tail the input landed in.
    pub fn painting(&self, view: ViewId, frame: &Arc<GridFrame>) {
        let painted = self.connection.client.as_ref().and_then(|client| {
            if self.connection.status != Status::Attached || !frame.scrollbar.at_tail() {
                return None;
            }
            Some(Painted {
                evidence: client.presentation_evidence(Some(view), frame)?,
            })
        });
        self.connection.painted.replace(painted);
    }
}

pub(crate) mod awaited;
#[cfg(test)]
mod blink_tests;
#[cfg(test)]
mod caret_look_tests;
pub(crate) mod coalesce;
pub(crate) mod converge;
pub(crate) mod measure;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_title_bar_shows_the_size_only_while_the_window_resizes() {
        let (client, mut rt) = crate::test_support::input_fixture_showing("");
        rt.frame(0.0);
        let mut at = |clock: f64| {
            rt.update(|desk, tx| {
                desk.clock = clock;
                desk.glance_size(&client, tx);
            });
            rt.state.size_glance()
        };
        // Attaching and the launch's first fits say nothing.
        assert_eq!(at(0.5), None);
        assert!(rt.state.last_size().is_some());
        rt.state.window_laid_out([1100.0, 720.0]);
        assert_eq!(
            rt.state.size_glance(),
            None,
            "the first layout is no resize"
        );
        rt.state.window_laid_out([900.0, 720.0]);
        assert_eq!(rt.state.size_glance(), rt.state.last_size());
        let mut at = |clock: f64| {
            rt.update(|desk, tx| {
                desk.clock = clock;
                desk.glance_size(&client, tx);
            });
            rt.state.size_glance()
        };
        assert!(at(1.0).is_some());
        assert_eq!(at(0.5 + SIZE_GLANCE + 0.01), None, "and goes once it rests");
    }

    #[test]
    fn the_cursor_blinks_only_while_the_connection_is_up() {
        // DECSCUSR 1: a blinking block, over text that blinks (SGR 5), so
        // each flip redraws the grid.
        let (client, mut rt) =
            crate::test_support::input_fixture_showing("\x1b[1 q\x1b[5mblink\x1b[0m");
        rt.frame(0.0);
        let mut blink_at = |clock: f64, status: Status| {
            rt.update(|desk, tx| {
                desk.clock = clock;
                desk.connection.status = status;
                desk.blink(&client, tx);
            });
            (rt.state.blink_on, rt.state.generation)
        };
        let (on, drawn) = blink_at(0.1, Status::Attached);
        assert!(on);
        // The dark phase of a live cursor.
        let (on, dark) = blink_at(0.7, Status::Attached);
        assert!(!on && dark > drawn);
        // The link drops mid-phase: the cursor comes back and stays.
        let (on, steady) = blink_at(0.8, Status::Connecting);
        assert!(on && steady > dark);
        for clock in [1.3, 1.9, 2.5, 60.7] {
            assert_eq!(blink_at(clock, Status::Connecting), (true, steady));
        }
        // Up again, it blinks again.
        assert!(!blink_at(61.9, Status::Attached).0);
    }

    fn uncertain_replica() -> crate::test_support::terminal::Replica {
        use phux_protocol::caps::{ServerCapabilities, ServerFeature, ServerFeatureSet};
        use phux_protocol::wire::frame::{Command, ErrorCode};
        let mut replica = crate::test_support::terminal::Replica::with_capabilities(
            20,
            4,
            1,
            ServerCapabilities::new()
                .with_features(ServerFeatureSet::with(&[ServerFeature::AcknowledgedInput])),
        );
        let _ = replica
            .client
            .apply_line(&replica.terminal, "possibly written");
        let sent = crate::wire_fixture::outbound(&replica.client);
        let request = crate::wire_fixture::request(&sent, |command| {
            matches!(command, Command::ApplyInput { .. })
        })
        .expect("original input request");
        crate::wire_fixture::refuse(
            &replica.client,
            request,
            ErrorCode::InputDeliveryUnknown,
            "uncertain input",
        );
        replica.feed("\r\nnew authority");
        replica
    }

    #[test]
    fn building_a_hidden_view_and_drawing_a_replaced_frame_keep_uncertainty() {
        let mut replica = uncertain_replica();
        let mut desk = crate::test_support::window();
        desk.connection.client = Some(Arc::clone(&replica.client));
        desk.connection
            .seed_view_sources(&[1; 16], &replica.sources);
        desk.connection.status = Status::Attached;
        let view = replica.views[0];
        let frame = replica.client.acquire_view(view).expect("current frame");
        desk.painting(view, &frame);
        assert!(
            replica.client.delivery_fenced(&replica.terminal),
            "building without the drawn callback is not presentation"
        );
        replica.feed("\r\nreplacement authority");
        desk.drawn();
        assert!(
            replica.client.delivery_fenced(&replica.terminal),
            "a late callback cannot acknowledge the replaced frame"
        );
        let current = replica
            .client
            .acquire_view(view)
            .expect("replacement frame");
        desk.painting(view, &current);
        desk.drawn();
        assert!(!replica.client.delivery_fenced(&replica.terminal));
    }

    #[test]
    fn a_drawn_callback_from_a_previous_connection_cannot_release_its_fence() {
        let replica = uncertain_replica();
        let mut desk = crate::test_support::window();
        desk.connection.client = Some(Arc::clone(&replica.client));
        desk.connection
            .seed_view_sources(&[1; 16], &replica.sources);
        desk.connection.status = Status::Attached;
        let view = replica.views[0];
        let frame = replica.client.acquire_view(view).expect("frame");
        desk.painting(view, &frame);
        replica
            .client
            .with_control(phux_client_runtime::control::ControlPlane::connection_opened);
        desk.drawn();
        assert!(replica.client.delivery_fenced(&replica.terminal));
    }
}
