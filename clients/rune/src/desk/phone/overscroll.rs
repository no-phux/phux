//! Scrollback's top gives like a rubber band, as a phone's scroll view
//! does: a finger dragging past the oldest row stretches the grid down
//! after it, less the further it goes, and a lift lets it spring back at
//! the finger's speed. A coast reaching the top bounces there. Only local
//! history stretches: a full-screen program or one reporting the mouse
//! owns its own scrolling, and the live tail has nothing past it to show.

use phux_protocol::ids::ResourceId;
use rune::{Live, Mods};

use super::super::Desk;
use super::swipe::rubber;

/// The fastest a coast arrives at the top with, in points a second, as
/// far as its bounce goes: a long throw bounces no further than a short
/// one, as on a phone.
const BOUNCE_MAX: f32 = 1200.0;

impl Desk {
    /// A scrolling finger's `dy` (positive toward older rows) over
    /// `terminal` at `at`: history scrolls, and past its top the grid
    /// stretches; moving back, the stretch gives way before history does.
    pub(super) fn scroll_touch(&mut self, terminal: &ResourceId, at: [f32; 2], dy: f32) {
        let over = self.stretched();
        if over <= 0.0 && !(dy > 0.0 && self.at_history_top(terminal)) {
            return self.wheel(terminal, at[0], at[1], dy, Mods::default());
        }
        let next = (over + dy).max(0.0);
        self.stretch(next);
        let rest = dy - (next - over);
        if rest != 0.0 {
            self.wheel(terminal, at[0], at[1], rest, Mods::default());
        }
    }

    /// How far past history's top the finger on the terminal has dragged.
    fn stretched(&self) -> f32 {
        let touch = self.phone.as_ref().and_then(|p| p.touch.as_ref());
        touch.map_or(0.0, |touch| touch.over)
    }

    fn stretch(&mut self, over: f32) {
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        let h = phone.stage[1].max(1.0);
        if let Some(touch) = phone.touch.as_mut() {
            touch.over = over;
        }
        phone.follow.overscroll.snap([0.0, rubber(over, h)]);
    }

    /// The finger lifted `over` past history's top (see [`Touch`]) at
    /// `speed` (points a second, positive toward older rows). True when
    /// it let go of a stretch, which springs back from there rather than
    /// coasting.
    ///
    /// [`Touch`]: super::touch::Touch
    pub(super) fn release_stretch(&self, over: f32, speed: f32) -> bool {
        if over <= 0.0 {
            return false;
        }
        if let Some(phone) = self.phone.as_ref() {
            phone
                .follow
                .overscroll
                .set_with_velocity([0.0; 2], [0.0, speed]);
        }
        true
    }

    /// A coast at `speed` met history's top: the grid carries on past it
    /// a little and springs back.
    pub(super) fn bounce(&self, terminal: &ResourceId, speed: f32) {
        if self.scrolls_history(terminal) {
            self.bounce_at(speed);
        }
    }

    /// The grid carries on past its top at `speed` and springs back.
    pub(super) fn bounce_at(&self, speed: f32) {
        if speed <= 0.0 {
            return;
        }
        if let Some(phone) = self.phone.as_ref() {
            let speed = speed.min(BOUNCE_MAX);
            phone
                .follow
                .overscroll
                .set_with_velocity([0.0; 2], [0.0, speed]);
        }
    }

    /// Whether `terminal` shows the top of its local history.
    pub(super) fn at_history_top(&self, terminal: &ResourceId) -> bool {
        self.scrolls_history(terminal)
            && self
                .view_of(terminal)
                .zip(self.connection.client.as_ref())
                .and_then(|(view, client)| client.acquire_view(view))
                .is_some_and(|frame| frame.scrollbar.offset == 0)
    }

    /// The stretch the shown terminal's grid follows on a phone, when its
    /// scrolling is local history's.
    pub(crate) fn scrollback_stretch(&self, terminal: &ResourceId) -> Option<&Live<[f32; 2]>> {
        let phone = self.phone.as_ref()?;
        let shown = self.connection.shown.as_ref()?;
        (&shown.resource == terminal && self.scrolls_history(terminal))
            .then_some(&phone.follow.overscroll)
    }
}
