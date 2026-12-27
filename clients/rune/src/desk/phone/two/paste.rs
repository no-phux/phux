//! Pasting: the clipboard is the system's to give, and what breaks lines in a
//! program that would run them is asked about first, as in the view of 1.x.
//! It goes to the program that was on the screen when it was asked for, or
//! nowhere.

use rune::Tx;

use crate::desk::input::paste::paste_needs_confirmation;
use crate::desk::{Desk, NoticeKind, Pending};
use crate::two::given::{GONE, Place, What, paste};
use crate::two::pane::Pane;

impl Desk {
    /// The person asked to paste.
    pub(crate) fn ask_paste_for_two(&mut self, tx: &mut Tx) {
        // Into an open draft it goes too ([`Self::paste_into_place`]).
        if self.active_composer().is_none() && !self.pastes_allowed() {
            return;
        }
        let Some(place) = self.place_of_two() else {
            self.give(What::Paste, None, &[paste("")]);
            return;
        };
        if self.native.is_some() && !self.rune_hosted() {
            // What was copied may be a picture, which answers this number.
            self.note_pick(place.clone());
            self.wait_for_paste(Some(place));
            if let Some(native) = &mut self.native {
                native.paste_requested = true;
            }
            return;
        }
        tx.read_clipboard(move |desk: &mut Self, content, _| {
            desk.paste_copied(place, content);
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
        let composer = self.phone.as_mut().map(|phone| &mut phone.composer);
        if let Some(draft) = composer.and_then(|all| all.open_draft_for(place.block())) {
            return draft.edit.insert(text);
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
