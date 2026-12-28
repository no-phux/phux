//! Looking for words in everything a block has shown, also in the lines that
//! only the server has: they are asked for as soon as the bar opens.

use phux_client_core::shown::{Letter, Match, Picture};
use phux_protocol::v2::client::ViewUp;

use super::pane::Pane;

/// What is looked for in a block, and the match the person is at.
#[derive(Debug, Default)]
pub(crate) struct Find {
    needle: String,
    /// Where the match starts that the person is at, and which of all it is.
    at: Option<(Letter, usize)>,
    all: usize,
    /// Whether older lines are on their way.
    waits: bool,
    /// Whether the server has older lines than those.
    is_short: bool,
}

impl Find {
    /// How far it is, and whether there is nothing to go to.
    pub(crate) fn status(&self) -> (String, bool) {
        let words = match self.at {
            _ if self.needle.is_empty() => String::new(),
            // Counted from the newest, the way they are walked.
            Some((_, index)) => {
                let more = if self.waits || self.is_short { "+" } else { "" };
                format!("{} of {}{more}", self.all - index, self.all)
            }
            None if self.waits => "looking further back…".to_owned(),
            None if self.is_short => "not in the lines that are kept here".to_owned(),
            None => "no matches".to_owned(),
        };
        let is_miss = self.at.is_none() && !self.waits && !self.needle.is_empty();
        (words, is_miss)
    }
}

impl Pane {
    /// Begin to look. What is returned asks for the older lines.
    pub(crate) fn open_find(&mut self) -> Option<ViewUp> {
        if self.find.is_some() {
            return None;
        }
        let asks = self.shown.ask_for_older();
        // From here on it says how far the match moves.
        self.shown.moved();
        self.find = Some(Find {
            waits: self.shown.waits_for_older(),
            is_short: self.seen().is_some_and(is_short),
            ..Find::default()
        });
        asks
    }

    /// Look for `needle`, from the newest line back. Where it is.
    pub(crate) fn look_for(&mut self, needle: &str) -> Option<Match> {
        let find = self.find.as_mut()?;
        needle.clone_into(&mut find.needle);
        find.at = None;
        let found = self.step_find(0);
        if found.is_none() {
            self.choose(None);
        }
        found
    }

    /// Go to an older match (-1), a newer one (1), or where it is (0). Where
    /// that is.
    pub(crate) fn step_find(&mut self, step: isize) -> Option<Match> {
        let picture = self.shown.seen()?;
        let find = self.find.as_mut()?;
        let matches = picture.find(&find.needle);
        let from = find.at.map(|(from, _)| from);
        let index = beside(&matches, from, step);
        find.all = matches.len();
        find.at = index.map(|index| (matches[index].0, index));
        let here = matches[index?];
        picture.mark(here);
        self.redraw();
        Some(here)
    }

    /// Keep the mark on its words when more lines came or the picture is
    /// another. Where to go when they brought the first match.
    pub(crate) fn keep_find(&mut self) -> Option<Match> {
        let moved = self.shown.moved();
        let waits = self.shown.waits_for_older();
        let picture = self.shown.seen()?;
        let (short, marked) = (is_short(picture), picture.has_mark());
        let find = self.find.as_mut()?;
        if let Some(((_, line), _)) = &mut find.at {
            *line = u32::try_from(i64::from(*line) + moved).unwrap_or(0);
        }
        let came = std::mem::replace(&mut find.waits, waits) && !waits;
        find.is_short = short;
        let was_at = find.at.is_some();
        if !came && (marked || !was_at) {
            return None;
        }
        self.step_find(0).filter(|_| !was_at)
    }

    pub(crate) fn close_find(&mut self) {
        if self.find.take().is_some() {
            self.choose(None);
        }
    }
}

/// Whether there is more than the picture has. A program with the screen to
/// itself has no lines from before.
fn is_short(picture: &Picture) -> bool {
    picture.leaves_out() && !picture.is_other_screen()
}

/// The match `step` on from `from`, around the ends. Without one to start
/// from, the newest.
fn beside(matches: &[Match], from: Option<Letter>, step: isize) -> Option<usize> {
    let last = matches.len().checked_sub(1)?;
    let Some((column, line)) = from else {
        return Some(last);
    };
    let place = |&((x, y), _): &Match| (y, x);
    let from = (line, column);
    let next = match step {
        0 => matches.iter().position(|one| place(one) >= from),
        1.. => {
            let next = matches.iter().position(|one| place(one) > from);
            next.or(Some(0))
        }
        _ => matches.iter().rposition(|one| place(one) < from),
    };
    Some(next.unwrap_or(last))
}

#[cfg(test)]
mod tests {
    use super::beside;

    #[test]
    fn matches_are_walked_around_the_ends() {
        let matches = [(3, 0), (9, 0), (1, 5)].map(|at| (at, at));
        assert_eq!(beside(&matches, None, -1), Some(2), "the newest first");
        for (from, step, next) in [
            ((1, 5), -1, 1),
            ((9, 0), -1, 0),
            ((3, 0), -1, 2),
            ((3, 0), 1, 1),
            ((1, 5), 1, 0),
            ((9, 0), 0, 1),
            ((0, 9), 0, 2),
        ] {
            assert_eq!(beside(&matches, Some(from), step), Some(next), "{from:?}");
        }
        assert_eq!(beside(&[], Some((0, 0)), 1), None);
    }
}
