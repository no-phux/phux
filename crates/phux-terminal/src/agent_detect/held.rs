//! How firmly what a hook said stands.

use std::time::{Duration, Instant};

use super::DetectedState;
use super::tick::{Look, Seen};

/// An agent that was not busy for so long, and then is, has gone on. One that
/// is sooner may be telling late what it did before the hook. An agent that
/// still waits for a person, while other work of it makes its title busy after
/// so long, is shown as working: nothing it says tells the two apart, and one
/// that works on would otherwise wait forever.
const NEWS_AFTER: Duration = Duration::from_secs(3);

/// Typing, an answer, the next hook, a rule for its screen and the end of the
/// agent end each of them. What it says beside its screen may be late.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// The next look replaces it.
    No,
    /// Unless it says beside its screen that it is idle, that is news.
    UntilNews,
    /// It waits for somebody. That it is busy is news only after a while in
    /// which it was not.
    Blocked { quiet_since: Option<Instant> },
}

impl Held {
    pub(super) const fn by(state: DetectedState) -> Self {
        match state {
            DetectedState::Blocked => Self::Blocked { quiet_since: None },
            DetectedState::Done => Self::UntilNews,
            DetectedState::Working | DetectedState::Idle => Self::No,
        }
    }

    /// Whether this look ends it.
    pub(super) fn ends_with(&mut self, look: &Look, now: Instant) -> bool {
        let is_over = match (&mut *self, look.seen) {
            (Self::No, _) | (_, Seen::Screen) => true,
            (_, Seen::Again) => false,
            (Self::UntilNews, seen) => seen == Seen::Aside && look.state != DetectedState::Idle,
            (Self::Blocked { quiet_since }, seen) => {
                let is_busy = seen == Seen::Aside && look.state == DetectedState::Working;
                goes_on(quiet_since, is_busy, now)
            }
        };
        if is_over {
            *self = Self::No;
        }
        is_over
    }
}

fn goes_on(quiet_since: &mut Option<Instant>, is_busy: bool, now: Instant) -> bool {
    if !is_busy {
        quiet_since.get_or_insert(now);
        return false;
    }
    let quiet = quiet_since.take();
    quiet.is_some_and(|since| now.duration_since(since) >= NEWS_AFTER)
}
