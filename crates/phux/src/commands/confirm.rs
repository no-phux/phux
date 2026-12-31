//! The confirmation every dangerous verb shares: `kill`, `rm`,
//! `signal interrupt|terminate|kill`, `detach`, and `approve` need `--yes` or a
//! terminal "y". Without a terminal and `--yes` the verb refuses with exit 2.

use std::io::{self, BufRead, IsTerminal};
use std::process::ExitCode;

/// The exit code of an unconfirmed dangerous verb: nothing was sent.
pub(crate) const NOT_CONFIRMED: u8 = 2;

/// Whether the verb may go ahead: `--yes`, or a "y" at a terminal prompt.
pub(crate) fn confirmed(yes: bool, action: &str) -> Result<(), ExitCode> {
    confirmed_for(false, yes, action)
}

/// [`confirmed`] for a `--json` verb: a refusal is the `confirmation_required`
/// error document, not prose.
pub(crate) fn confirmed_for(json: bool, yes: bool, action: &str) -> Result<(), ExitCode> {
    let stdin = io::stdin();
    let interactive = stdin.is_terminal();
    consent_for(json, yes, interactive, action, || read_answer(&stdin))
}

/// The part of [`confirmed_for`] that does not look at the terminal itself. It
/// adds the computer that `action` is about, when that is another one.
pub(crate) fn consent_for(
    json: bool,
    yes: bool,
    interactive: bool,
    action: &str,
    answer: impl FnOnce() -> Option<String>,
) -> Result<(), ExitCode> {
    asked(json, yes, interactive, (action, None), answer).map(drop)
}

/// [`confirmed_for`] where a person may also answer `a`, for more than the
/// verb does by itself: `more` says what. Whether they did.
pub(crate) fn confirmed_or_more(
    json: bool,
    yes: bool,
    action: &str,
    more: &str,
) -> Result<bool, ExitCode> {
    let stdin = io::stdin();
    let interactive = stdin.is_terminal();
    let action = (action, Some(more));
    asked(json, yes, interactive, action, || read_answer(&stdin))
}

fn asked(
    json: bool,
    yes: bool,
    interactive: bool,
    (action, more): (&str, Option<&str>),
    answer: impl FnOnce() -> Option<String>,
) -> Result<bool, ExitCode> {
    if yes {
        return Ok(false);
    }
    // What is asked is about the pane there, not the one of that number here.
    let there = crate::commands::attach::far::on_there();
    let action = phux_protocol::text::plain_message(&format!("{action}{there}"));
    if !interactive {
        return Err(refuse(
            json,
            format!(
                "refusing to {action} without confirmation: pass --yes \
                 (stdin is not a terminal, so there is no one to ask)"
            ),
        ));
    }
    // Interactive prompt deliberately has no diagnostic label or newline.
    let more = more.map(|more| format!(", a: {more}"));
    eprint!("phux: {action}? [y/N{}] ", more.as_deref().unwrap_or(""));
    let reply = answer().unwrap_or_default();
    let is_more = more.is_some() && reply.trim().eq_ignore_ascii_case("a");
    if is_more || is_yes(&reply) {
        return Ok(is_more);
    }
    if json {
        return Err(refuse(json, format!("{action}: not confirmed")));
    }
    info!("not confirmed; nothing was sent");
    Err(ExitCode::from(NOT_CONFIRMED))
}

fn refuse(json: bool, message: String) -> ExitCode {
    use crate::commands::json_err::{Refusal, codes};
    Refusal::new(
        codes::CONFIRMATION_REQUIRED,
        message,
        "nothing was sent; pass --yes to confirm",
        NOT_CONFIRMED,
    )
    .emit(json)
}

fn is_yes(reply: &str) -> bool {
    matches!(reply.trim().to_ascii_lowercase().as_str(), "y" | "yes")
}

fn read_answer(stdin: &io::Stdin) -> Option<String> {
    let mut line = String::new();
    let read = stdin.lock().read_line(&mut line).ok()?;
    (read > 0).then_some(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn yes_or_a_typed_yes_confirms_and_nothing_else_does() {
        assert!(consent_for(false, true, false, "kill x", || None).is_ok());
        assert!(consent_for(false, false, true, "kill x", || Some("y\n".to_owned())).is_ok());
        assert!(consent_for(false, false, true, "kill x", || Some(" YES ".to_owned())).is_ok());
        for reply in [
            None,
            Some(String::new()),
            Some("n\n".to_owned()),
            Some("yep".to_owned()),
        ] {
            assert_eq!(
                consent_for(false, false, true, "kill x", || reply),
                Err(ExitCode::from(NOT_CONFIRMED))
            );
        }
        assert_eq!(
            consent_for(false, false, false, "kill x", || unreachable!("never asks")),
            Err(ExitCode::from(NOT_CONFIRMED))
        );
    }

    #[test]
    fn a_takes_more_only_where_it_was_offered() {
        let says = |more, reply: &str| {
            asked(false, false, true, ("kill x", more), || {
                Some(reply.to_owned())
            })
        };
        assert_eq!(says(Some("those too"), "a\n"), Ok(true));
        assert_eq!(says(Some("those too"), "y\n"), Ok(false));
        let no = Err(ExitCode::from(NOT_CONFIRMED));
        assert_eq!(says(Some("those too"), "\n"), no);
        assert_eq!(says(None, "a\n"), no);
    }

    /// Under `--json` an unconfirmed verb still exits 2 having sent nothing;
    /// only the channel changes. `--yes` never asks.
    #[test]
    fn a_json_refusal_keeps_the_exit_status() {
        assert_eq!(
            consent_for(true, false, false, "kill x", || unreachable!("never asks")),
            Err(ExitCode::from(NOT_CONFIRMED))
        );
        assert_eq!(
            consent_for(true, false, true, "kill x", || Some("n\n".to_owned())),
            Err(ExitCode::from(NOT_CONFIRMED))
        );
        assert!(consent_for(true, true, false, "kill x", || None).is_ok());
    }
}
