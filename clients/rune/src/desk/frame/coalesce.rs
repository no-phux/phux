//! Resizes coalesced while the hand is still moving.
//!
//! A window corner or a divider on the move changes the panes' grids
//! nearly every frame. Each size sent is a SIGWINCH, and the program in
//! the pane (a shell's prompt, vim, an agent's TUI) redraws for it, so a
//! resize that sent every frame made them flicker and reflow garbage while
//! the window moved. A divider sent nothing until release instead, so a
//! long drag showed clipped, stale text the whole way.
//!
//! While a resize is under way (the window's size changed less than
//! [`RESIZE_SETTLE`] ago, or a divider is held) the window sends at most
//! one size per [`RESIZE_EVERY`], so text reflows while the hand pauses,
//! and the exact final size the moment it rests or lets go. The drawn
//! panes follow the hand every frame either way: only what the programs
//! hear waits.

use std::time::Duration;

use rune::Tx;

use super::super::Desk;

/// The least time between two sizes sent during a resize: ten a second.
pub(crate) const RESIZE_EVERY: f64 = 0.1;

/// How long after the window's last size change its resize counts as
/// still under way.
pub(crate) const RESIZE_SETTLE: f64 = 0.12;

/// When sizes were sent and whether one is owed.
#[derive(Debug)]
pub(crate) struct Coalesce {
    /// When a size was last sent, on the app clock.
    sent: f64,
    /// Until when the window's own size counts as still changing.
    live_until: f64,
    /// A changed size the throttle held back, sent once it allows.
    owed: bool,
    /// What keeps the sizes sent true to the server's (`frame::converge`).
    pub(super) converge: super::converge::Converge,
}

impl Default for Coalesce {
    fn default() -> Self {
        Self {
            sent: f64::NEG_INFINITY,
            live_until: f64::NEG_INFINITY,
            owed: false,
            converge: super::converge::Converge::default(),
        }
    }
}

impl Desk {
    /// [`RESIZE_EVERY`], for the budget's bound.
    #[cfg(test)]
    pub(crate) const RESIZE_EVERY: f64 = RESIZE_EVERY;

    /// Fit every pane now, as a poll does.
    #[cfg(test)]
    pub(crate) fn fit_now(&mut self) {
        self.fit();
    }

    /// The cells last sent for `terminal`.
    #[cfg(test)]
    pub(crate) fn last_fit(&self, terminal: &phux_protocol::ids::ResourceId) -> Option<(u16, u16)> {
        self.connection.fitted.get(terminal).map(|(size, _)| *size)
    }

    /// The window's size changed: a live resize is under way for a moment.
    pub(crate) fn resize_live(&mut self) {
        self.connection.pointer.resize.live_until = self.clock + RESIZE_SETTLE;
    }

    /// Whether the panes' sizes are on the move: the window's corner or a
    /// divider in the hand.
    pub(crate) fn resizing(&self) -> bool {
        self.connection.divider.dragging() || self.clock < self.connection.pointer.resize.live_until
    }

    /// Whether a changed size waits: a resize is under way and one was
    /// sent less than [`RESIZE_EVERY`] ago.
    pub(super) fn resize_held(&self) -> bool {
        self.resizing() && self.clock - self.connection.pointer.resize.sent < RESIZE_EVERY
    }

    /// A fit begins: what it holds back it owes again.
    pub(super) const fn resize_begin(&mut self) {
        self.connection.pointer.resize.owed = false;
    }

    /// A changed size waited for the throttle.
    pub(super) const fn resize_owed(&mut self) {
        self.connection.pointer.resize.owed = true;
    }

    /// A size reached the server's queue.
    pub(super) fn resize_sent(&mut self) {
        self.connection.pointer.resize.sent = self.clock;
        crate::perf::RESIZES_SENT.incr();
    }

    /// Wake for a size owed: when the throttle next allows one, or when
    /// the window comes to rest, whichever is first. A held divider waits
    /// only for the throttle: its release sends at once.
    fn wake_resize(&self, tx: &mut Tx) {
        let gate = &self.connection.pointer.resize;
        if !gate.owed {
            return;
        }
        let next = gate.sent + RESIZE_EVERY;
        let at = if self.connection.divider.dragging() {
            next
        } else {
            next.min(gate.live_until)
        };
        tx.wake_after(Duration::from_secs_f64((at - self.clock).max(0.001)));
    }

    /// Wake for whatever fit is waiting: a phone's settling viewport, a
    /// size a resize under way held back, or an arrangement on its way.
    pub(in crate::desk) fn wake_fits(&self, tx: &mut Tx) {
        self.wake_phone_fit(tx);
        self.wake_resize(tx);
        self.wake_arrangement(tx);
    }
}

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceId;
    use phux_protocol::wire::frame::FrameKind;

    use super::*;

    fn resizes(client: &phux_client_runtime::Client) -> Vec<(u16, u16)> {
        crate::wire_fixture::outbound(client)
            .into_iter()
            .filter_map(|frame| match frame {
                FrameKind::ResizeTerminal { cols, rows, .. } => Some((cols, rows)),
                _ => None,
            })
            .collect()
    }

    fn terminal(desk: &Desk) -> ResourceId {
        desk.shown_resource().expect("a terminal").clone()
    }

    /// The window's corner dragged a point a frame for a second at 120 Hz:
    /// a handful of sizes, then the exact final one once it rests.
    #[test]
    fn a_live_resize_sends_a_few_sizes_and_the_last_at_rest() {
        let (client, mut rt) = crate::test_support::input_fixture_showing("");
        rt.frame(0.0);
        let desk = &mut rt.state;
        let id = terminal(desk);
        desk.window_laid_out([1100.0, 720.0]);
        let _ = resizes(&client);
        let frames = 120_u16;
        let mut width = 900.0;
        for frame in 0..frames {
            desk.clock = 10.0 + f64::from(frame) / 120.0;
            width = 900.0 - f32::from(frame);
            desk.window_laid_out([width + 200.0, 720.0]);
            desk.laid_out(id.clone(), [0.0, 0.0, width, 600.0]);
            desk.fit();
        }
        let during = resizes(&client);
        assert!(
            (1..=11).contains(&during.len()),
            "{} sizes in a second",
            during.len()
        );
        assert!(desk.resizing(), "still under way");
        desk.clock += RESIZE_SETTLE;
        desk.fit();
        let rest = resizes(&client);
        let fitted = desk.metrics().fit([width, 600.0]);
        assert_eq!(rest.last(), Some(&fitted), "the exact size at rest");
        assert!(rest.len() <= 1, "{rest:?}");
        desk.clock += 1.0;
        desk.fit();
        assert!(resizes(&client).is_empty(), "nothing more once sent");
    }

    #[test]
    fn a_resize_at_rest_goes_at_once() {
        let (client, mut rt) = crate::test_support::input_fixture_showing("");
        rt.frame(0.0);
        let desk = &mut rt.state;
        let id = terminal(desk);
        let _ = resizes(&client);
        desk.clock = 5.0;
        desk.laid_out(id, [0.0, 0.0, 500.0, 300.0]);
        assert_eq!(resizes(&client), [desk.metrics().fit([500.0, 300.0])]);
    }
}
