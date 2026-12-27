//! Looking for words in a picture, in every line it has.

use libghostty_vt::Error;

use super::{Letter, Picture};
use crate::engine::ghostty::scan_history_for_needle;

/// More of them are of no use to anyone.
const MOST: usize = 10_000;

/// Where words are: their first letter and their last.
pub type Match = (Letter, Letter);

impl Picture {
    /// Where `needle` is, oldest first, whether its letters are large or
    /// small. A line that the screen broke is one line.
    #[must_use]
    pub fn find(&self, needle: &str) -> Vec<Match> {
        if needle.is_empty() {
            return Vec::new();
        }
        let found = scan_history_for_needle(self.terminal(), needle, MOST, false);
        let found = found.unwrap_or_default().into_iter();
        found
            .map(|(first, last)| ((first.x, first.y), (last.x, last.y)))
            .collect()
    }

    /// Mark exactly these letters, as a choice of the person is.
    pub fn mark(&self, (first, last): Match) {
        // Refused, it is only not marked.
        let _ = self.try_mark(first, last);
    }

    fn try_mark(&self, first: Letter, last: Letter) -> Result<(), Error> {
        let (first, last) = (self.at_letter(first)?, self.at_letter(last)?);
        let terminal = self.terminal();
        terminal.set_selection(Some(terminal.select(first, last, false)))?;
        Ok(())
    }

    /// Whether anything is marked or chosen.
    #[must_use]
    pub fn has_mark(&self) -> bool {
        self.terminal().selection().is_ok_and(|some| some.is_some())
    }
}

#[cfg(test)]
mod tests {
    use libghostty_vt::Error;

    use super::Picture;

    #[test]
    fn words_are_found_in_any_case_and_marked() -> Result<(), Error> {
        let mut picture = Picture::new((20, 2), (8, 16))?;
        picture.write(b"an Error\r\nfine\r\nerror: a line that is broken\r\n");
        let found = picture.find("error");
        assert_eq!(found, [((3, 0), (7, 0)), ((0, 2), (4, 2))]);
        assert!(!picture.has_mark());
        picture.mark(found[0]);
        assert_eq!(picture.chosen().as_deref(), Some("Error"));
        assert_eq!(picture.find("line that is").len(), 1);
        assert!(picture.find("").is_empty());
        Ok(())
    }
}
