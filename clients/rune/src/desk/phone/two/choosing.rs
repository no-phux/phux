//! A finger held still chooses words, and they are copied as it lifts, as in
//! the view of 1.x: a phone has no key for it.

use std::time::Duration;

use phux_client_core::shown::Letter;
use rune::{Drag, Tx};

use super::Mode;
use crate::desk::phone::Phone;
use crate::desk::phone::haptics::Feedback;
use crate::desk::phone::touch::HOLD;
use crate::desk::{Desk, NoticeKind};
use crate::num;

impl Desk {
    /// A finger that rests long enough begins to choose where it is.
    pub(super) fn hold_two(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let touch = self
            .phone
            .as_ref()
            .and_then(Phone::two)
            .and_then(|on| on.touch.as_ref());
        let Some(touch) = touch.filter(|touch| touch.mode == Mode::Pending) else {
            return false;
        };
        let left = HOLD - (clock - touch.since);
        if left > 0.0 {
            tx.wake_after(Duration::from_secs_f64(left));
            return false;
        }
        let from = self.letter_of_two(touch.at);
        if let Some(touch) = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .and_then(|on| on.touch.as_mut())
        {
            touch.mode = from.map_or(Mode::Nothing, Mode::Choose);
        }
        if let Some(from) = from {
            self.choose_in_two(from, from);
            self.phone_feedback(Feedback::Hold, tx);
        }
        true
    }

    /// The column and the row under a point of the room.
    pub(super) fn cell_of_two(&self, at: [f32; 2]) -> Option<(u16, u16)> {
        let cell = self.two_cell();
        let on = self.phone.as_ref().and_then(Phone::two)?;
        let [x, y] = on.two.pane.as_ref()?.lie(cell, on.room)?.inside(at);
        Some((num::sat_u16(x / cell[0]), num::sat_u16(y / cell[1])))
    }

    /// The letter under a point of the room.
    fn letter_of_two(&self, at: [f32; 2]) -> Option<Letter> {
        let (column, row) = self.cell_of_two(at)?;
        Some(self.two()?.pane.as_ref()?.seen()?.letter(column, row))
    }

    /// The finger went on to `at`.
    pub(super) fn choose_on(&mut self, from: Letter, at: [f32; 2]) {
        if let Some(to) = self.letter_of_two(at) {
            self.choose_in_two(from, to);
        }
    }

    fn choose_in_two(&mut self, from: Letter, to: Letter) {
        if let Some(pane) = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .and_then(|on| on.two.pane.as_mut())
        {
            pane.choose(Some((from, to)));
        }
    }

    pub(super) fn choose_nothing_in_two(&mut self) {
        if let Some(pane) = self
            .phone
            .as_mut()
            .and_then(Phone::two_mut)
            .and_then(|on| on.two.pane.as_mut())
        {
            pane.choose(None);
        }
    }

    /// The finger lifted: copy what it chose, and offer to paste there.
    pub(super) fn copy_from_two(&mut self, drag: &Drag, tx: &mut Tx) {
        let native_chrome = self.native_chrome();
        if let Some(native) = self.native.as_mut().filter(|_| native_chrome) {
            native.paste_menu = Some(drag.window_point());
        }
        let pane = self.two().and_then(|two| two.pane.as_ref());
        let Some(text) = pane.and_then(|pane| pane.seen()?.chosen()) else {
            return;
        };
        tx.copy(text);
        self.say(NoticeKind::Info, "Copied");
        self.phone_feedback(Feedback::Copied, tx);
    }
}
