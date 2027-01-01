//! What the model is told beside a request when 1.x is asking. The only place
//! that says a caller speaks 1.x.

use phux_core::block::{Attribution, CreatorGeneration, Evidence, Party};

/// The one registration every 1.x creator has. A creator that registers for
/// real gets a later one.
pub(super) const GENERATION: CreatorGeneration = CreatorGeneration::ZERO;

/// Nobody said, and nothing guesses.
pub(super) fn unknown() -> Attribution {
    Attribution {
        party: Party::Unknown.into(),
        evidence: Evidence::Imported.into(),
        label: None,
    }
}
