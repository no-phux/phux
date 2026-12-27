//! The Screenshot command: on a phone, a photo or a file picked for the
//! terminal with the keyboard.

use super::{Desk, NoticeKind};

impl Desk {
    /// The phone's photos and files, for the terminal with the keyboard now.
    pub(in crate::desk) fn screenshot(&mut self) {
        if self.native.is_some() {
            self.attach_from_phone();
        } else {
            self.say(
                NoticeKind::Error,
                "Screenshots aren't available on this device.",
            );
        }
    }
}
