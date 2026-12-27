//! Where the person reads in what a block showed before.

use phux_protocol::v2::Data;
use phux_protocol::v2::client::ViewUp;
use phux_protocol::v2::terminal::older_bytes;

use super::{Picture, Shown, Then};

impl Shown {
    /// Move through its history, up when `lines` is less than 0. What is
    /// returned asks for lines that are older than what is here.
    pub fn scroll(&mut self, lines: isize) -> Option<ViewUp> {
        self.go(lines < 0, Then::Stay, |seen| seen.scroll(lines))
    }

    fn go(&mut self, is_up: bool, then: Then, go: impl FnOnce(&mut Picture)) -> Option<ViewUp> {
        let seen = self.back.as_mut().or(self.now.as_mut())?;
        go(seen);
        let is_at_top = is_up && seen.is_at_top();
        if !seen.is_back() {
            self.drop_back();
        }
        if then == Then::Top && self.older.is_some() {
            self.older = Some(Then::Top);
        }
        is_at_top.then(|| self.want_older(then)).flatten()
    }

    /// Ask for the lines that are older than what is here, to search in them.
    /// `None` when there are none, or they are on their way.
    pub fn ask_for_older(&mut self) -> Option<ViewUp> {
        self.want_older(Then::Stay)
    }

    /// What was read in is at its end: go on with what the block shows now.
    fn drop_back(&mut self) {
        if let Some((back, now)) = self.back.take().zip(self.now.as_mut()) {
            now.scrolled = back.scrolled;
        }
    }

    fn want_older(&mut self, then: Then) -> Option<ViewUp> {
        let stream = self.stream()?;
        let seen = self.seen()?;
        let may_come = seen.leaves_out && !seen.is_deep && !seen.is_other_screen();
        if !may_come || self.older.is_some() {
            return None;
        }
        self.older = Some(then);
        let bytes = Data(older_bytes(0));
        Some(ViewUp { stream, bytes })
    }

    /// Whether older lines are on their way.
    #[must_use]
    pub const fn waits_for_older(&self) -> bool {
        self.older.is_some()
    }

    /// Back to what it shows now. Whether it was elsewhere.
    pub fn come_back(&mut self) -> bool {
        let was_back = self.seen().is_some_and(Picture::is_back);
        if let Some(back) = &mut self.back {
            back.bottom();
        }
        self.drop_back();
        // What is on its way may come. It is no longer read in.
        if let Some(now) = &mut self.now {
            now.bottom();
        }
        was_back
    }
}
