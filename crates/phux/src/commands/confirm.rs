//! The confirmation every dangerous verb shares: `kill`, `rm`,
//! `signal interrupt|terminate|kill`, `detach`, and `approve` need `--yes` or a
//! terminal "y". It names the computer, when that is another one.

use std::process::ExitCode;

use super::attach::far::on_there;
use super::consent;
pub(crate) use super::consent::NOT_CONFIRMED;

/// Whether the verb may go ahead: `--yes`, or a "y" at a terminal prompt.
pub(crate) fn confirmed(yes: bool, action: &str) -> Result<(), ExitCode> {
    confirmed_for(false, yes, action)
}

/// [`confirmed`] for a `--json` verb: a refusal is the `confirmation_required`
/// error document, not prose.
pub(crate) fn confirmed_for(json: bool, yes: bool, action: &str) -> Result<(), ExitCode> {
    // What is asked is about the pane there, not the one of that number here.
    consent::confirmed_for(json, yes, &format!("{action}{}", on_there()))
}

/// The part of [`confirmed_for`] that does not look at the terminal itself.
pub(crate) fn consent_for(
    json: bool,
    yes: bool,
    interactive: bool,
    action: &str,
    answer: impl FnOnce() -> Option<String>,
) -> Result<(), ExitCode> {
    let action = format!("{action}{}", on_there());
    consent::consent_for(json, yes, interactive, &action, answer)
}
