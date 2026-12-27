//! The one face of every place a pane can't show: a symbol, a short title,
//! one sentence that says what happened, then one primary action and any
//! quieter ones. The raw words a failure came with wait behind Details.
//! The desktop draws it with the shared [`marked_state`]; a phone with its
//! own touch-sized stage ([`super::phone::stage`]).

use super::super::icons;
use crate::desk::link::Standing;

/// The symbol over the words: what the wait or the failure is about.
pub(super) fn glyph(standing: &Standing) -> &'static rune::Icon {
    match standing {
        Standing::Connecting(_) | Standing::Closed(_) | Standing::Unreachable(_) => {
            &icons::MACHINES
        }
        Standing::Incompatible(_) | Standing::NoCli(_) | Standing::Installing => &icons::BOLT,
        Standing::Starting
        | Standing::NoSessions
        | Standing::NoTerminals
        | Standing::Ended(_)
        | Standing::Restoring(_)
        | Standing::Opening
        | Standing::OpeningStalled => &icons::PROMPT,
    }
}
