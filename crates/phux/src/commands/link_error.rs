//! What to do when the server refused, or is not reached.

use std::sync::OnceLock;

use phux_client::blocks::LinkError;
use phux_protocol::v2::server::Failure;
use phux_protocol::wire::frame::ErrorCode;

use super::json_err::{CliError, Refusal, codes};
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE};

/// Where to find what there is.
pub(crate) const LIST: &str = "`phux ls` lists the sessions, and with the name of one what is in it";

/// How to go on where a program has ended.
pub(crate) const START_AGAIN: &str = "`phux relaunch --help` says how to start it again, `phux restore` starts \
                           all that a restart of the server ended, and `phux spawn` opens a new block";

/// The server on that computer speaks 1.x.
pub(crate) fn there(computer: Option<&str>) -> Refusal {
    let whose = computer.map_or_else(|| "this server".to_owned(), |name| format!("'{name}'"));
    let message = format!("{whose} runs phux 1.x, and this computer 2.0");
    let remedy = if computer.is_some() {
        "run `phux update` there; until then `phux attach --ssh USER@HOST` goes to it"
    } else {
        "run `phux update` there"
    };
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// What to do about the target of this process, when it is a name on another
/// computer and the verb takes only numbers from there.
static BY_NUMBER: OnceLock<String> = OnceLock::new();

pub(crate) fn set_by_number(hint: String) {
    let _ = BY_NUMBER.set(hint);
}

pub(crate) fn by_number() -> Option<&'static str> {
    BY_NUMBER.get().map(String::as_str)
}

impl From<LinkError> for Refusal {
    fn from(why: LinkError) -> Self {
        let message = why.to_string();
        match why {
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
