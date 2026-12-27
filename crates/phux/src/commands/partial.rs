//! Saying at the user's eye level that an answer is partial.
//!
//! A federation hub answers `GET_STATE` with a merged snapshot plus one
//! `ERROR` per unreachable satellite ([`phux_client::state::StateView`] keeps
//! them). Only terminals aggregate; session and window lists never do, so an
//! unreachable satellite cannot add or hide a session. Hence two rules:
//!
//! - Verbs that read (`phux ls`): the partial answer stands. Warn on stderr
//!   (and in the `--json` `unreachable` list) and exit 0.
//! - Verbs that resolve a Terminal target (`kill`, `tag`, `agent set`, ...): a
//!   miss against a partial view may be a pane on the unseen side, so it gets
//!   its own sentence and [`EXIT_PARTIAL_VIEW`], never "no such target". A hit
//!   still warns, since a set-valued selector may have matched a subset.

use crate::commands::attach::far;
use crate::commands::json_err::{CliError, Refusal};

/// `err` with `why` and the computer that was asked, for a person. `--json`
/// keeps the document that scripts know, save for a target that must be
/// spelled otherwise.
pub(crate) fn explained(mut err: CliError, exit: u8, why: Option<String>) -> Refusal {
    if let Some(remedy) = far::by_number() {
        remedy.clone_into(&mut err.remedy);
    }
    let human = std::iter::once(err.message.clone())
        .chain(why)
        .chain(far::asked().map(|name| format!("asked of '{name}'")))
        .chain(std::iter::once(err.remedy.clone()))
        .collect();
    Refusal::from_error(err, exit).with_human(human)
}

#[cfg(test)]
mod tests {
    
    
    
    

}
