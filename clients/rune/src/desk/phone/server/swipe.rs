//! A finger that goes sideways over a block: to the tab beside, and past the
//! last one to the next session. How it moves and when it goes there is that
//! of 1.x ([`crate::desk::phone::swipe`]).

use phux_core::block::TabKey;

use super::{Mode, OnPhone};
use crate::desk::Desk;
use crate::desk::phone::swipe::{Across, Beside, EDGE};
use crate::server::{Server, Turn};

impl OnPhone {
    pub(in crate::desk::phone) const fn across(&mut self) -> Option<&mut Across> {
        match &mut self.touch {
            Some(touch) => Some(&mut touch.across),
            None => None,
        }
    }
}

impl Desk {
    /// What a finger does that goes sideways by `dx` and landed `from` the
    /// left edge.
    pub(super) fn sideways(&self, dx: f32, from: f32) -> Mode {
        if from <= EDGE && dx > 0.0 {
            Mode::Pull
        } else if self.server_slides(dx) {
            Mode::Slide
        } else {
            Mode::Page
        }
    }

    /// Whether more of a picture wider than the phone is that way.
    fn server_slides(&self, dx: f32) -> bool {
        let cell = self.server_cell();
        let on = self.phone.server();
        let lie = on.and_then(|on| on.server.pane.as_ref()?.lie(cell, on.room));
        lie.is_some_and(|lie| lie.has_more(dx))
    }

    /// False when no computer over protocol 2 is on the screen.
    pub(crate) fn go_beside_on_server(&mut self, next: &Beside) -> bool {
        self.goes_on_server(|server| server.go_beside(next))
    }

    /// A tab that the person chose from the strip.
    pub(crate) fn go_to_tab_on_server(&mut self, tab: TabKey) {
        self.phone.swipe.arrival = None;
        self.goes_on_server(|server| server.show_tab(tab));
    }

    fn goes_on_server(&mut self, go: impl FnOnce(&mut Server) -> Turn) -> bool {
        let on = self.phone.server_mut();
        let Some(on) = on.filter(|on| on.aside.is_none()) else {
            return false;
        };
        let turn = go(&mut on.server);
        self.took_turn(turn);
        true
    }
}
