//! The read-only and destructive hints that a row's [`Touches`] mean.

use super::{Touches, row};

/// The two hints one tool carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hints {
    /// Nothing the tool does changes server state.
    pub read_only: bool,
    /// It can end a process, cut a client off, or type into what runs.
    pub destructive: bool,
}

/// What an unmapped tool is annotated as: the most conservative claim.
pub const UNMAPPED: Hints = Hints {
    read_only: false,
    destructive: true,
};

/// The hints `touches` means.
#[must_use]
pub const fn hints(touches: Touches) -> Hints {
    match touches {
        Touches::Acts | Touches::Ends | Touches::LocalExec => UNMAPPED,
        Touches::Reads | Touches::LocalRead => Hints {
            read_only: true,
            destructive: false,
        },
        Touches::Writes | Touches::LocalWrite => Hints {
            read_only: false,
            destructive: false,
        },
    }
}

/// The hints for `tool`, or `None` with no row.
#[must_use]
pub fn hints_for(tool: &str) -> Option<Hints> {
    row(tool).map(|row| hints(row.touches))
}
