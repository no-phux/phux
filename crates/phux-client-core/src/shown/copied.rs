//! What the program of a block writes to the clipboard.

use std::cell::RefCell;
use std::rc::Rc;

use libghostty_vt::{Error, Terminal};

use crate::engine::ClipboardText;
use crate::engine::ghostty::clipboard_text;

/// What a program put on the clipboard and nobody took yet.
#[derive(Debug, Default)]
pub(super) struct Copied(Rc<RefCell<Option<ClipboardText>>>);

impl Copied {
    /// From now on, hear what is written to the clipboard in `terminal`.
    pub(super) fn listen(&self, terminal: &mut Terminal<'static>) -> Result<(), Error> {
        let copied = Rc::clone(&self.0);
        phux_vt::effects::update(terminal, |on| {
            on.clipboard_write = Some(Box::new(move |write| {
                if let Some(text) = clipboard_text(&write) {
                    copied.replace(Some(ClipboardText(text)));
                }
                write.reply(Ok(())).finish()
            }));
        })
    }

    pub(super) fn take(&self) -> Option<ClipboardText> {
        self.0.take()
    }
}

#[cfg(test)]
mod tests {
    use libghostty_vt::{Error, Terminal};

    use super::Copied;

    #[test]
    fn the_last_copy_counts_and_reading_gets_no_answer() -> Result<(), Error> {
        let mut terminal = Terminal::new(20, 4)?;
        let copied = Copied::default();
        terminal.vt_write(b"\x1b]52;c;b2xk\x07");
        copied.listen(&mut terminal)?;
        assert_eq!(copied.take(), None);
        terminal.vt_write(b"\x1b]52;c;b25l\x07\x1b]52;c;dH");
        terminal.vt_write(b"dv\x07\x1b]52;c;?\x07");
        assert_eq!(copied.take().map(|text| text.0), Some("two".to_owned()));
        assert_eq!(copied.take(), None);
        // Emptying it is not a copy.
        terminal.vt_write(b"\x1b]52;c;\x07");
        assert_eq!(copied.take(), None);
        Ok(())
    }
}
