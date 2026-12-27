//! Pasting: the clipboard is the system's to give, and what breaks lines in a
//! program that would run them is asked about first, as in the view of 1.x.
//! It goes to the program that was on the screen when it was asked for, or
//! nowhere.

use phux_protocol::input::InputEvent;
use phux_protocol::input::paste::{PasteEvent, PasteTrust};
use rune::Tx;

use crate::desk::input::paste::paste_needs_confirmation;
use crate::desk::{Desk, NoticeKind, Pending};
use crate::two::given::{GONE, Place, What};
use crate::two::pane::Pane;

impl Desk {
    /// The person asked to paste.
    pub(in crate::desk) fn ask_paste_for_two(&mut self, tx: &mut Tx) {
        if !self.pastes_allowed() {
            return;
        }
        let Some(place) = self.place_of_two() else {
            self.give(What::Paste, None, &[paste("")]);
            return;
        };
        if self.native.is_some() && !self.rune_hosted() {
            self.wait_for_paste(Some(place));
            if let Some(native) = &mut self.native {
                native.paste_requested = true;
            }
            return;
        }
        tx.read_clipboard(move |desk: &mut Self, content, _| {
            desk.paste_into_place(place, content.text());
        });
    }

    /// Where the clipboard's text goes that the system was asked for.
    pub(crate) const fn wait_for_paste(&mut self, place: Option<Place>) {
        if let Some(phone) = &mut self.phone {
            phone.two.given.paste = place;
        }
    }

    /// That place, once.
    pub(in crate::desk) fn take_paste_place(&mut self) -> Option<Place> {
        self.phone.as_mut()?.two.given.paste.take()
    }

    /// Text for `place`.
    pub(crate) fn paste_into_place(&mut self, place: Place, text: &str) {
        if text.is_empty() {
            return;
        }
        if !self.pastes_allowed() {
            return self.say(NoticeKind::Error, "Nothing was pasted.");
        }
        let pane = self.two().and_then(|two| two.pane.as_ref());
        let brackets = pane.is_some_and(Pane::brackets_pastes);
        if paste_needs_confirmation(brackets, text) {
            self.pending = Some(Pending::PasteInto(place, text.to_owned()));
            return;
        }
        self.send_paste_into(place, text);
    }

    /// The person wants it there.
    pub(in crate::desk) fn send_paste_into(&mut self, place: Place, text: &str) {
        if !self.give(What::Paste, Some(place), &[paste(text)]) {
            let words = What::Paste.failed(GONE);
            self.say(NoticeKind::Error, words.unwrap_or_default());
        }
    }
}

/// A paste of the person's own. What needs a question had it here, as in 1.x,
/// so that the server doesn't refuse its lines.
fn paste(text: &str) -> InputEvent {
    InputEvent::Paste(PasteEvent {
        trust: PasteTrust::Trusted,
        data: text.as_bytes().to_vec(),
    })
}
