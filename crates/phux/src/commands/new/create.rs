//! Exact session creation and truthful admission/execution-stage diagnostics.

use crate::commands::json_err::{Refusal, codes};

/// The refusal of a new session whose name another has.
pub(crate) fn name_taken(name: &str) -> Refusal {
    Refusal::new(
        codes::SESSION_EXISTS,
        format!("session '{name}' already exists"),
        format!("attach it with `phux attach {name}`, or pick another name"),
        1,
    )
}
