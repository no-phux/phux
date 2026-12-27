//! Text that a person chooses in a picture to copy it. A fingertip is wider
//! than a letter, so it goes by whole words.

use libghostty_vt::Error;
use libghostty_vt::grid_ref::GridRef;
use libghostty_vt::point::{Coordinate, Point};

use super::Picture;

/// A letter's place: its column, and its line counted from the oldest.
pub type Letter = (u16, u32);

impl Picture {
    /// The letter that is on screen now at a column and a row.
    #[must_use]
    pub fn letter(&self, column: u16, row: u16) -> Letter {
        let (columns, rows) = self.extent();
        let line = self.first() + i64::from(row.min(rows.saturating_sub(1)));
        let column = column.min(columns.saturating_sub(1));
        (column, line.try_into().unwrap_or(u32::MAX))
    }

    /// Choose the words from one letter to another, whichever is first.
    /// `false`: there is no word, and nothing is chosen.
    #[must_use]
    pub fn choose(&self, from: Letter, to: Letter) -> bool {
        self.choose_words(from, to).unwrap_or(false)
    }

    fn choose_words(&self, one: Letter, other: Letter) -> Result<bool, Error> {
        let backwards = (other.1, other.0) < (one.1, one.0);
        let (from, to) = if backwards {
            (other, one)
        } else {
            (one, other)
        };
        let (from, to) = (self.at_letter(from)?, self.at_letter(to)?);
        let terminal = self.terminal();
        let first = terminal.select_word_between(from, to).finish()?;
        let last = terminal.select_word_between(to, from).finish()?;
        let words = first.zip(last);
        let words = words.map(|(first, last)| terminal.select(first.start(), last.end(), false));
        let is_some = words.is_some();
        terminal.set_selection(words)?;
        Ok(is_some)
    }

    pub(super) fn at_letter(&self, (x, y): Letter) -> Result<GridRef<'_>, Error> {
        self.terminal().grid_ref(Point::Screen(Coordinate { x, y }))
    }

    /// Choose nothing.
    pub fn choose_nothing(&self) {
        // Refused, there is nothing to unmark either.
        let _ = self.terminal().set_selection(None);
    }

    /// What is chosen, with the lines that the screen broke made whole.
    #[must_use]
    pub fn chosen(&self) -> Option<String> {
        let terminal = self.terminal();
        let chosen = terminal.selection().ok()??;
        let mut formatter = phux_vt::selection_formatter(terminal, chosen).ok()?;
        formatter.set_unwrap(true).ok()?;
        let mut bytes = vec![0; formatter.format_len().ok()?];
        let length = formatter.format_buf(&mut bytes).ok()?;
        bytes.truncate(length);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        (!text.trim().is_empty()).then_some(text)
    }
}

#[cfg(test)]
mod tests {
    use libghostty_vt::Error;

    use super::Picture;

    #[test]
    fn whole_words_are_chosen_from_either_end() -> Result<(), Error> {
        let mut picture = Picture::new((20, 4), (8, 16))?;
        picture.write(b"cargo build --locked\r\nerror in main.rs");
        let (error, build) = (picture.letter(2, 1), picture.letter(8, 0));
        assert!(picture.choose(error, error));
        assert_eq!(picture.chosen().as_deref(), Some("error"));
        for (from, to) in [(build, error), (error, build)] {
            assert!(picture.choose(from, to));
            let chosen = picture.chosen();
            assert_eq!(chosen.as_deref(), Some("build --locked\nerror"));
        }
        picture.choose_nothing();
        assert_eq!(picture.chosen(), None);
        assert!(!picture.choose(picture.letter(3, 3), picture.letter(9, 3)));
        Ok(())
    }

    #[test]
    fn it_stays_with_its_words_as_lines_come() -> Result<(), Error> {
        let mut picture = Picture::new((20, 4), (8, 16))?;
        picture.write(b"one\r\ntwo\r\nthree\r\n");
        let two = picture.letter(1, 1);
        assert!(picture.choose(two, two));
        picture.write(b"four\r\nfive\r\nsix\r\n");
        assert_eq!(picture.chosen().as_deref(), Some("two"));
        assert!(picture.choose(two, two), "the letter is the same one");
        assert_eq!(picture.chosen().as_deref(), Some("two"));
        Ok(())
    }
}
