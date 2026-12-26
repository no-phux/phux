//! What a block is drawn from, and where in it a person is.

use std::sync::atomic::{AtomicU64, Ordering};

use libghostty_vt::mode::Mode;
use libghostty_vt::point::{Coordinate, Point};
use libghostty_vt::screen::Screen;
use libghostty_vt::terminal::ScrollViewport;
use libghostty_vt::{Error, Terminal};

use phux_protocol::v2::terminal::USUAL_HISTORY;

use super::copied::Copied;
use crate::engine::ClipboardText;

/// More than any picture has, or it could not be told whether that is all.
const MOST_LINES: usize = 200_000;
const MOST_BYTES: usize = 256 * 1024 * 1024;

/// How far below its old place what a person reads is looked for: what the
/// program wrote while a picture was drawn.
const MOST_NEW: u64 = 4_000;

/// Counts pictures, so that no two have the same number.
static PICTURES: AtomicU64 = AtomicU64::new(1);

/// A terminal that is a new one with every starting picture.
pub struct Picture {
    terminal: Terminal<'static>,
    number: u64,
    /// There are older lines than it came with, or it can't be told.
    pub(super) leaves_out: bool,
    /// It came with more lines than one that nobody asked for.
    pub(super) is_deep: bool,
    /// What its program copied since it is all here.
    copied: Copied,
    extent: (u16, u16),
    /// How many lines the person moved down in all, in this picture and those
    /// before it.
    pub(super) scrolled: i64,
}

impl std::fmt::Debug for Picture {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut shows = f.debug_struct("Picture");
        shows.field("number", &self.number);
        shows.field("extent", &self.extent).finish_non_exhaustive()
    }
}

impl Picture {
    pub(super) fn new((cols, rows): (u16, u16), cell: (u16, u16)) -> Result<Self, Error> {
        let mut terminal = Terminal::new(cols, rows)?;
        terminal.set_scrollback_max_lines(Some(MOST_LINES))?;
        terminal.set_scrollback_max_bytes(Some(MOST_BYTES))?;
        phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
        terminal.resize(cols, rows, cell.0.into(), cell.1.into())?;
        Ok(Self {
            terminal,
            number: PICTURES.fetch_add(1, Ordering::Relaxed),
            leaves_out: false,
            is_deep: false,
            copied: Copied::default(),
            extent: (cols, rows),
            scrolled: 0,
        })
    }

    /// What draws it: a [`crate::grid::GridProjector`], or a renderer.
    #[must_use]
    pub const fn terminal(&self) -> &Terminal<'static> {
        &self.terminal
    }

    pub(super) const fn terminal_mut(&mut self) -> &mut Terminal<'static> {
        &mut self.terminal
    }

    /// Tells it from every other one, for what draws it.
    #[must_use]
    pub fn number(&self) -> u128 {
        self.number.into()
    }

    /// There are older lines than it has, or that can't be told.
    #[must_use]
    pub const fn leaves_out(&self) -> bool {
        self.leaves_out
    }

    pub(super) fn write(&mut self, bytes: &[u8]) {
        self.terminal.vt_write(bytes);
    }

    pub(super) fn copied(&self) -> Option<ClipboardText> {
        self.copied.take()
    }

    /// How many lines the person moved down in all. What arrives or goes above
    /// the screen does not count, nor does another picture.
    #[must_use]
    pub const fn scrolled(&self) -> i64 {
        self.scrolled
    }

    /// How many columns and rows it has.
    #[must_use]
    pub const fn extent(&self) -> (u16, u16) {
        self.extent
    }

    /// The first line on screen, and how many there are in all.
    fn at(&self) -> (u64, u64) {
        let bar = self.terminal.scrollbar();
        bar.map_or((0, 0), |bar| (bar.offset, bar.total))
    }

    /// The first line on screen, counted from the oldest it has.
    #[must_use]
    pub fn first(&self) -> i64 {
        i64::try_from(self.at().0).unwrap_or(i64::MAX)
    }

    /// How many lines it has, the screen included.
    fn lines(&self) -> u64 {
        self.at().1
    }

    /// It is all here, and nothing was written since.
    pub(super) fn complete(&mut self) -> Result<(), Error> {
        let history = self.lines().saturating_sub(self.extent.1.into());
        // What is behind a program's own screen can't be counted.
        self.leaves_out |= self.is_other_screen();
        self.is_deep = history > USUAL_HISTORY.into();
        self.copied.listen(&mut self.terminal)?;
        Ok(())
    }

    /// How many lines there are below what is on screen.
    #[must_use]
    pub fn below(&self) -> u64 {
        let (first, all) = self.at();
        all.saturating_sub(first + u64::from(self.extent.1))
    }

    /// Whether something else than the newest lines is on screen.
    #[must_use]
    pub fn is_back(&self) -> bool {
        self.below() > 0
    }

    /// Whether the oldest line it has is on screen.
    #[must_use]
    pub fn is_at_top(&self) -> bool {
        self.at().0 == 0
    }

    /// A program such as an editor has the screen to itself. That one has no
    /// history.
    #[must_use]
    pub fn is_other_screen(&self) -> bool {
        self.terminal
            .active_screen()
            .is_ok_and(|screen| screen == Screen::Alternate)
    }

    /// Whether the program tells a paste from typing.
    #[must_use]
    pub fn brackets_pastes(&self) -> bool {
        let mode = self.terminal.mode(Mode::BRACKETED_PASTE);
        mode.unwrap_or(false)
    }

    /// Whether the program takes the pointer.
    #[must_use]
    pub fn takes_pointer(&self) -> bool {
        self.terminal.is_mouse_tracking().unwrap_or(false)
    }

    /// Whether a wheel is arrow keys to its program.
    #[must_use]
    pub fn wheel_is_arrows(&self) -> bool {
        self.is_other_screen() && self.terminal.mode(Mode::ALT_SCROLL).unwrap_or(false)
    }

    fn go(&mut self, to: ScrollViewport) {
        let before = self.first();
        // Refused, it stays where it is.
        let _ = self.terminal.scroll_viewport(to);
        self.scrolled += self.first() - before;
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
    use libghostty_vt::Error;

    use super::Picture;

    fn lines(from: u32, to: u32) -> Result<Picture, Error> {
        let mut picture = Picture::new((20, 4), (8, 16))?;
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
    fn reading_goes_on_in_a_picture_with_more() -> Result<(), Error> {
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
    fn what_is_read_stays_while_more_is_written() -> Result<(), Error> {
        let mut picture = lines(0, 100)?;
        picture.scroll(-20);
        let read = first(&picture);
        picture.terminal.vt_write(b"more\r\nand more\r\n");
        assert_eq!(first(&picture), read);
        assert_eq!(picture.below(), 22);
        Ok(())
    }
}
