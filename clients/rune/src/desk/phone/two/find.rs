//! The find bar over a block of protocol 2. The bar and its keys are those of
//! 1.x ([`crate::desk::find`]).

use phux_client_core::shown::Match;
use rune::Tx;

use crate::desk::Desk;
use crate::desk::phone::Phone;
use crate::two::find::Find;
use crate::two::pane::Pane;

impl Desk {
    pub(in crate::desk) fn find_on_two(&self) -> Option<&Find> {
        self.two()?.pane.as_ref()?.find.as_ref()
    }

    pub(in crate::desk) fn open_find_on_two(&mut self) {
        let Some(on) = self.phone.as_mut().and_then(Phone::two_mut) else {
            return;
        };
        if let Some(up) = on.two.pane.as_mut().and_then(Pane::open_find) {
            on.two.computer.say(up);
        }
    }

    /// Look for what is in the field, from the newest line back.
    pub(in crate::desk) fn search_on_two(&mut self) {
        let needle = self.connection.find_query.text.clone();
        self.finds_on_two(|pane| pane.look_for(&needle));
    }

    pub(in crate::desk) fn step_find_on_two(&mut self, step: isize) {
        self.finds_on_two(|pane| pane.step_find(step));
    }

    pub(in crate::desk) fn close_find_on_two(&mut self) {
        self.finds_on_two(|pane| {
            pane.close_find();
            None
        });
    }

    /// Once a turn: the match stays on its words, and the field goes with
    /// the block it was for.
    pub(super) fn keep_find_on_two(&mut self, tx: &mut Tx) {
        self.finds_on_two(Pane::keep_find);
        if self.shows_two() && self.connection.find_query.focused && !self.is_finding() {
            self.connection.find_query.focused = false;
            self.blur_closed_find(tx);
        }
    }

    /// Have the screen where `find` leads.
    fn finds_on_two(&mut self, find: impl FnOnce(&mut Pane) -> Option<Match>) {
        let cell = self.two_cell();
        let on = self.phone.as_mut().and_then(Phone::two_mut);
        let Some(on) = on.filter(|on| on.aside.is_none()) else {
            return;
        };
        let Some(pane) = &mut on.two.pane else {
            return;
        };
        if let Some((first, _)) = find(pane) {
            on.coast = None;
            pane.go_to(first, cell, on.room);
        }
        pane.draw();
    }
}
