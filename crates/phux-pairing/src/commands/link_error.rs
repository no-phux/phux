//! What to do when the server refused, or is not reached.

use std::sync::OnceLock;

use phux_client::blocks::LinkError;
use phux_protocol::v2::server::Failure;
use phux_protocol::wire::frame::ErrorCode;

use super::json_err::{CliError, Refusal, codes};
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE};

/// Where to find what there is.
pub const LIST: &str = "`phux ls` lists the sessions, and with the name of one what is in it";

/// How to go on where a program has ended.
pub const START_AGAIN: &str = "`phux relaunch --help` says how to start it again, `phux restore` starts \
                           all that a restart of the server ended, and `phux spawn` opens a new block";

/// The server on that computer speaks 1.x.
#[must_use]
pub fn there(computer: Option<&str>) -> Refusal {
    let whose = computer.map_or_else(|| "this server".to_owned(), |name| format!("'{name}'"));
    let message = format!("{whose} runs phux 1.x, and this computer 2.0");
    let remedy = if computer.is_some() {
        "run `phux update` there; until then `phux attach --ssh USER@HOST` goes to it"
    } else {
        "run `phux update` there"
    };
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// The computer that this process's target is on, when it is another one.
static ASKED: OnceLock<String> = OnceLock::new();

pub fn set_asked(computer: &str) {
    let _ = ASKED.set(computer.to_owned());
}

/// `error` with the blocks in it as they are named from here, when it is about
/// another computer. The server there, and a verb that knows only a number,
/// say `@N`. What names the computer after it stays.
pub(super) fn told_here(error: &CliError) -> Option<CliError> {
    let computer = ASKED.get()?;
    let there = format!(" on '{computer}'");
    let mut error = error.clone();
    for words in [&mut error.message, &mut error.remedy] {
        if !words.contains(&there) {
            *words = with_computer(words, computer);
        }
    }
    Some(error)
}

/// Each `@N` in `words` becomes `computer/@N`, but not a part of a longer word.
#[must_use]
pub fn with_computer(words: &str, computer: &str) -> String {
    let mut said = String::with_capacity(words.len());
    let mut before = ' ';
    for (at, one) in words.char_indices() {
        let is_word = before.is_alphanumeric() || "/._-".contains(before);
        let rest = words[at..].strip_prefix('@');
        if !is_word && rest.is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_digit())) {
            said.push_str(computer);
            said.push('/');
        }
        said.push(one);
        before = one;
    }
    said
}

/// The server that was asked is of 2.0 too, and could not read a request that
/// has something newer in it, such as a new option.
fn older() -> Refusal {
    let (whose, remedy) = ASKED.get().map_or_else(
        || {
            (
                "the server".to_owned(),
                "`phux upgrade` replaces it, and what runs in it goes on",
            )
        },
        |name| (format!("phux on '{name}'"), "run `phux update` there"),
    );
    let message = format!(
        "{whose} is older than this phux and does not know all that was asked, so nothing was done"
    );
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// What to do about the target of this process, when it is a name on another
/// computer and the verb takes only numbers from there.
static BY_NUMBER: OnceLock<String> = OnceLock::new();

pub fn set_by_number(hint: String) {
    let _ = BY_NUMBER.set(hint);
}

pub fn by_number() -> Option<&'static str> {
    BY_NUMBER.get().map(String::as_str)
}

impl From<LinkError> for Refusal {
    fn from(why: LinkError) -> Self {
        let message = why.to_string();
        match why {
            LinkError::Refused(failed) if failed.is_from_older() => older(),
            LinkError::Refused(failed) => {
                let unknown = failed.outcome == Some(Failure::Unknown);
                let code = match failed.code {
                    _ if unknown => codes::OUTCOME_UNKNOWN,
                    ErrorCode::NotFound => codes::NO_SUCH_TARGET,
                    ErrorCode::PermissionDenied => codes::PERMISSION_DENIED,
                    _ => codes::CLI_ERROR,
                };
                let exit = if failed.code == ErrorCode::NotFound {
                    EXIT_FAILURE
                } else {
                    EXIT_USAGE
                };
                let reason = failed.refusal.map(|refusal| refusal.reason);
                let remedy = match reason.as_deref() {
                    Some("nothing_to_show") => {
                        Some("if it has ended, `phux relaunch --help` says how to start it again")
                    }
                    Some("ended") => Some(START_AGAIN),
                    Some("still_running") => {
                        Some("`phux signal --help` says how to end what runs there")
                    }
                    // Said when a change named something on another computer.
                    _ if failed.code == ErrorCode::NotFound => by_number().or(Some(LIST)),
                    _ => None,
                };
                let error = CliError::new(code, message, remedy.unwrap_or_default());
                Self::from_error(
                    match reason {
                        Some(reason) => error.with_cause_code(reason),
                        None => error,
                    },
                    exit,
                )
            }
            LinkError::NotOne(not_one) if not_one.candidates.is_empty() => {
                Self::new(codes::NO_SUCH_TARGET, message, LIST, EXIT_FAILURE)
            }
            LinkError::NotOne(_) => Self::new(codes::AMBIGUOUS_TARGET, message, "", EXIT_USAGE),
            LinkError::NotLetIn(_) => Self::new(codes::PERMISSION_DENIED, message, "", EXIT_USAGE),
            LinkError::Old => there(None),
            LinkError::Newer => Self::new(codes::UNSUPPORTED_SERVER, message, "", EXIT_FAILURE),
            LinkError::Unreached(_)
            | LinkError::Io(_)
            | LinkError::Over(_)
            | LinkError::Dismissed => {
                let remedy = "`phux status` says whether the server still runs";
                Self::new(codes::SERVER_DISCONNECTED, message, remedy, EXIT_FAILURE)
            }
            LinkError::Silent(_) => {
                let remedy = "`phux doctor` looks for what is wrong";
                Self::new(codes::TIMEOUT, message, remedy, EXIT_UNREACHABLE)
            }
            LinkError::Nonsense(_) => Self::new(codes::TRANSPORT, message, "", EXIT_FAILURE),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::with_computer;

    #[test]
    fn a_number_from_there_gets_its_computer_once() {
        for (said, is) in [
            ("@3 may still be running", "box/@3 may still be running"),
            ("open `x @6 y`, not '@7'", "open `x box/@6 y`, not 'box/@7'"),
            ("`phux kill box/@3` ends it", "`phux kill box/@3` ends it"),
            ("me@10.0.0.1, @N and @", "me@10.0.0.1, @N and @"),
        ] {
            assert_eq!(with_computer(said, "box"), is);
        }
    }
}
