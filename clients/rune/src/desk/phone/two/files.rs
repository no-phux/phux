//! A picture or a file for a program: which one it is for is known when it is
//! asked for, as the system's picker can stay open while the person goes on.

use rune::ClipboardContent;

use crate::desk::phone::Phone;
use crate::desk::phone::attach::ANSWERABLE;
use crate::desk::{Desk, NoticeKind};
use crate::two::given::{GONE, Place};

/// What is said while one is on its way.
const SENDING: &str = "Sending the file…";

impl Desk {
    /// The paperclip: the system asks which.
    pub(in crate::desk) fn ask_file_for_two(&mut self) {
        let place = self.place_of_two().filter(|_| self.pastes_allowed());
        let Some(place) = place else {
            return self.say(NoticeKind::Error, "Nothing here takes a file.");
        };
        self.note_pick(place);
        if let Some(native) = &mut self.native {
            native.attach_requested = true;
        }
    }

    /// Keep where the answer to the next request goes.
    pub(super) fn note_pick(&mut self, place: Place) {
        let (Some(native), Some(phone)) = (&mut self.native, &mut self.phone) else {
            return;
        };
        native.attachments += 1;
        let picks = &mut phone.two.given.picks;
        picks.truncate(ANSWERABLE - 1);
        picks.push_front((native.attachments, place));
    }

    pub(in crate::desk) fn newest_pick(&self) -> Option<u64> {
        let picks = &self.phone.as_ref()?.two.given.picks;
        picks.front().map(|(id, _)| *id)
    }

    /// Where the answer to this request goes. Several may follow one.
    pub(in crate::desk) fn place_picked_for(&self, id: u64) -> Option<Place> {
        let mut picks = self.phone.as_ref()?.two.given.picks.iter();
        let found = picks.find(|(other, _)| *other == id);
        found.map(|(_, place)| place.clone())
    }

    /// What was copied: a picture, or text.
    pub(super) fn paste_copied(&mut self, place: Place, content: &ClipboardContent) {
        let image = content.image().filter(|_| content.text().is_empty());
        match image {
            Some(image) => self.send_file_to_place(place, "png", image.png().to_vec()),
            None if content.text().is_empty() => {
                self.say(NoticeKind::Error, "Nothing here can be pasted.");
            }
            None => self.paste_into_place(place, content.text()),
        }
    }

    /// Send it to the computer of `place`, and its path into the program.
    pub(crate) fn send_file_to_place(&mut self, place: Place, extension: &str, data: Vec<u8>) {
        let on = self.phone.as_mut().and_then(Phone::two_mut);
        let Some(on) = on.filter(|on| on.two.has(&place)) else {
            return self.say(NoticeKind::Error, format!("Not sent: {GONE}"));
        };
        on.two.send_file(place, extension, data);
        self.say(NoticeKind::Info, SENDING);
    }

    /// That is over with the last one.
    pub(super) fn end_sending(&mut self) {
        let on = self.phone.as_ref().and_then(Phone::two);
        if on.is_some_and(|on| !on.two.sends_files()) {
            self.dismiss_notices(|notice| notice.text == SENDING);
        }
    }
}
