//! What a block is drawn from, and where in it a person is.

use libghostty_vt::Terminal;
use libghostty_vt::mode::Mode;
use libghostty_vt::point::{Coordinate, Point};
use libghostty_vt::screen::Screen;
use libghostty_vt::terminal::ScrollViewport;

use phux_protocol::v2::terminal::{USUAL_HISTORY, leaves_out};

use super::says::Copied;
use crate::attach::outcome::AttachError;

/// More than any picture has, or it could not be told whether that is all.
const MOST_LINES: usize = 200_000;
const MOST_BYTES: usize = 256 * 1024 * 1024;

/// How far below its old place what a person reads is looked for: what the
/// program wrote while a picture was drawn.
const MOST_NEW: u64 = 4_000;

/// A terminal that is a new one with every starting picture.
pub(super) struct Picture {
    pub(super) terminal: Terminal<'static>,
    /// Tells it from the one before, for the renderer.
    pub(super) number: u128,
    /// It came without some older lines, as far as can be told.
    pub(super) leaves_out: bool,
    /// It came with more lines than one that nobody asked for.
    pub(super) is_deep: bool,
    /// What its program copied since it is all here.
    pub(super) copied: Copied,
    extent: (u16, u16),
}

impl Picture {
    pub(super) fn new(
        (cols, rows): (u16, u16),
        cell: (u16, u16),
        number: u128,
    ) -> Result<Self, AttachError> {
        let mut terminal = Terminal::new(cols, rows)?;
        terminal.set_scrollback_max_lines(Some(MOST_LINES))?;
        terminal.set_scrollback_max_bytes(Some(MOST_BYTES))?;
        phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
        terminal.resize(cols, rows, cell.0.into(), cell.1.into())?;
        Ok(Self {
            terminal,
            number,
            leaves_out: false,
            is_deep: false,
            copied: Copied::default(),
            extent: (cols, rows),
        })
    }

    pub(super) const fn extent(&self) -> (u16, u16) {
        self.extent
    }

    /// The first line on screen, and how many there are in all.
    fn at(&self) -> (u64, u64) {
        let bar = self.terminal.scrollbar();
        bar.map_or((0, 0), |bar| (bar.offset, bar.total))
    }

    /// The first line on screen, counted from the oldest it has.
    pub(super) fn first(&self) -> i64 {
        i64::try_from(self.at().0).unwrap_or(i64::MAX)
    }

    /// How many lines it has, the screen included.
    fn lines(&self) -> u64 {
        self.at().1
    }

    /// It is all here, and nothing was written since.
    pub(super) fn complete(&mut self) {
        let history = self.lines().saturating_sub(self.extent.1.into());
        // What is behind a program's own screen can't be counted.
        self.leaves_out = self.is_other_screen() || leaves_out(history);
        self.is_deep = history > USUAL_HISTORY.into();
        self.copied.listen(&mut self.terminal);
    }

    /// How many lines there are below what is on screen.
    pub(super) fn below(&self) -> u64 {
        let (first, all) = self.at();
        all.saturating_sub(first + u64::from(self.extent.1))
    }

    pub(super) fn is_back(&self) -> bool {
        self.below() > 0
    }

    pub(super) fn is_at_top(&self) -> bool {
        self.at().0 == 0
    }

    /// A program such as an editor has the screen to itself. That one has no
    /// history.
    pub(super) fn is_other_screen(&self) -> bool {
        self.terminal
            .active_screen()
            .is_ok_and(|screen| screen == Screen::Alternate)
    }

    /// Whether the program takes the pointer.
    pub(super) fn takes_pointer(&self) -> bool {
        self.terminal.is_mouse_tracking().unwrap_or(false)
    }

    /// Whether a wheel is arrow keys to its program.
    pub(super) fn wheel_is_arrows(&self) -> bool {
        self.is_other_screen() && self.terminal.mode(Mode::ALT_SCROLL).unwrap_or(false)
    }

    fn go(&mut self, to: ScrollViewport) {
        if let Err(why) = self.terminal.scroll_viewport(to) {
            tracing::debug!(%why, "a pane does not scroll");
        }
    }

    pub(super) fn scroll(&mut self, lines: isize) {
        self.go(ScrollViewport::Delta(lines));
    }

    pub(super) fn top(&mut self) {
        self.go(ScrollViewport::Top);
    }

    pub(super) fn bottom(&mut self) {
        self.go(ScrollViewport::Bottom);
    }

    /// Have so many lines below what is on screen.
    pub(super) fn go_back(&mut self, below: u64) {
        self.bottom();
        self.scroll(
            isize::try_from(below)
                .unwrap_or(isize::MAX)
                .saturating_neg(),
        );
    }

    /// Show what `old` does. The program may have written since, so it is
    /// looked for from the same place on.
    pub(super) fn go_where(&mut self, old: &Self) {
        let below = old.below();
        let (first, _) = old.at();
        let rows = u64::from(self.extent.1);
        let wanted: Vec<_> = (0..rows).map(|row| old.line(first + row)).collect();
        let start = self.lines().saturating_sub(below + rows);
        let found = (0..MOST_NEW.min(start + 1)).find(|new| {
            let from = start - new;
            let mut rows = (from..).zip(&wanted);
            rows.all(|(line, wanted)| self.line(line) == *wanted)
        });
        self.go_back(below + found.unwrap_or(0));
    }

    /// The text of one line.
    fn line(&self, line: u64) -> String {
        let mut text = String::new();
        let Ok(y) = u32::try_from(line) else {
            return text;
        };
        for x in 0..self.extent.0 {
            let mut letters = ['\0'; 8];
            let cell = self.terminal.grid_ref(Point::Screen(Coordinate { x, y }));
            let some = cell.and_then(|cell| cell.graphemes(&mut letters));
            match some {
                Ok(n) if n > 0 => text.extend(&letters[..n.min(letters.len())]),
                _ => text.push(' '),
            }
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::Picture;
    use crate::attach::outcome::AttachError;

    fn lines(from: u32, to: u32) -> Result<Picture, AttachError> {
        let mut picture = Picture::new((20, 4), (8, 16), 1)?;
        for line in from..to {
            let line = format!("line {line}\r\n");
            picture.terminal.vt_write(line.as_bytes());
        }
        Ok(picture)
    }

    fn first(picture: &Picture) -> String {
        picture.line(picture.at().0).trim_end().to_owned()
    }

    #[test]
    fn reading_goes_on_in_a_picture_with_more() -> Result<(), AttachError> {
        let mut old = lines(50, 100)?;
        assert!(!old.is_back());
        old.scroll(-10);
        assert_eq!((first(&old), old.below()), ("line 87".to_owned(), 10));
        // More before it, and more was written since.
        let mut new = lines(0, 130)?;
        new.go_where(&old);
        assert_eq!((first(&new), new.below()), ("line 87".to_owned(), 40));
        // It is no longer there: about as far back, then.
        let mut other = lines(500, 600)?;
        other.go_where(&old);
        assert_eq!(other.below(), 10);
        new.top();
        assert_eq!(first(&new), "line 0");
        assert!(new.is_at_top());
        new.bottom();
        assert!(!new.is_back());
        Ok(())
    }

    #[test]
    fn what_is_read_stays_while_more_is_written() -> Result<(), AttachError> {
        let mut picture = lines(0, 100)?;
        picture.scroll(-20);
        let read = first(&picture);
        picture.terminal.vt_write(b"more\r\nand more\r\n");
        assert_eq!(first(&picture), read);
        assert_eq!(picture.below(), 22);
        Ok(())
    }
}
