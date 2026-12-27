//! How firmly what a hook said stands.

use super::DetectedState;

/// Typing, an answer, the next hook and the end of the agent end each of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Held {
    /// The next look replaces it.
    No,
    /// A rule that matches does, and not a screen that says nothing.
    UntilARule,
    /// The agent waits for somebody. A title or a progress that calls it busy
    /// may be from just before, so only a rule for its screen ends it.
    Blocked,
}

impl Held {
    pub(super) const fn by(state: DetectedState) -> Self {
        match state {
            DetectedState::Blocked => Self::Blocked,
            DetectedState::Done => Self::UntilARule,
            DetectedState::Working | DetectedState::Idle => Self::No,
        }
    }

    /// Whether a look ends it at which a rule `matched`, one for what is said
    /// beside the screen if it `is_aside`.
    pub(super) const fn ends_with(self, matched: bool, is_aside: bool) -> bool {
        match self {
            Self::No => true,
            Self::UntilARule => matched,
            Self::Blocked => matched && !is_aside,
        }
    }
}
