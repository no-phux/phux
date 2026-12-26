//! Pasting: the clipboard is the system's to give, and what breaks lines in a
//! program that would run them is asked about first, as in the view of 1.x.

use rune::Tx;

use crate::desk::input::paste::paste_needs_confirmation;
use crate::desk::{Desk, Pending};

impl Desk {
    /// The person asked to paste.
    pub(in crate::desk) fn ask_paste_for_two(&mut self, tx: &mut Tx) {
        if !self.pastes_allowed() {
            return;
        }
        if let Some(native) = &mut self.native {
            native.paste_requested = true;
            return;
        }
        let block = self.two().and_then(|two| Some(two.pane.as_ref()?.block));
        tx.read_clipboard(move |desk: &mut Self, content, _| {
            let now = desk.two().and_then(|two| Some(two.pane.as_ref()?.block));
            if now == block {
                desk.paste_for_two(content.text());
            }
        });
    }

    /// Text for the block on screen.
    pub(in crate::desk) fn paste_for_two(&mut self, text: &str) {
        let pane = self.two().and_then(|two| two.pane.as_ref());
        let Some(pane) = pane.filter(|_| !text.is_empty()) else {
            return;
        };
        let named = pane.frame.as_ref().map(|frame| frame.terminal_id.clone());
        match named {
            Some(id) if paste_needs_confirmation(pane.brackets_pastes(), text) => {
                self.pending = Some(Pending::Paste(id, text.to_owned()));
            }
            _ => {
                self.paste_into_two(text);
            }
        }
    }
}
