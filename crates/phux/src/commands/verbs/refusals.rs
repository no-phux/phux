//! What a 2.0 server refuses, and what to do instead. A command named here
//! works when it is typed as it stands.

use phux_client::blocks::LinkError;
use phux_protocol::v2::server::Failure;
use phux_protocol::wire::frame::ErrorCode;

use crate::commands::Command;
use crate::commands::agent::AgentAction;
use crate::commands::agent::tree::{SurfaceAction, TreeAction};
use crate::commands::attach::far;
use crate::commands::json_err::{CliError, Refusal, codes};
use crate::commands::own_program::back_to_one;
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE};

/// Where to find what there is.
pub(super) const LIST: &str =
    "`phux ls` lists the sessions, and with the name of one what is in it";

/// How to go on where a program has ended.
const START_AGAIN: &str = "`phux relaunch --help` says how to start it again, `phux restore` starts \
                           all that a restart of the server ended, and `phux spawn` opens a new block";

/// Does what the JSON requests of 1.x were for. Those name arrangements and
/// activations, which 2.0 does not have.
const ONCE: &str = "`phux spawn --help` says how `--idempotency-key` opens a terminal only once \
                    and `--retain` keeps it when its program ends, and `phux resource wait --help` how to wait for the end of its program";

/// Nothing can be run in `target`, because what ran there has ended. The server
/// says the same of what is typed there.
pub(super) fn has_ended(target: &str) -> Refusal {
    let message = format!("what ran in '{target}' has ended, so nothing was typed");
    let error = CliError::new(codes::CLI_ERROR, message, START_AGAIN);
    Refusal::from_error(error.with_cause_code("ended"), EXIT_USAGE)
}

/// Whether what was asked may have been done all the same.
pub(super) fn is_unknown(why: &Refusal) -> bool {
    let codes = [
        codes::OUTCOME_UNKNOWN,
        codes::SERVER_DISCONNECTED,
        codes::TIMEOUT,
    ];
    codes.contains(&why.err.code)
}

/// `what`, a flag or a word of a command, does nothing on a 2.0 server.
/// `instead` does what it was for, or is empty.
pub(super) fn not_here(what: &str, instead: &str) -> Refusal {
    let message = format!("{what} does not work on a phux 2.0 server");
    Refusal::new(codes::UNSUPPORTED_SERVER, message, instead, EXIT_USAGE)
}

/// `what`, a flag, asks for something that this 2.0 server is too old for.
pub(super) fn not_yet_here(what: &str) -> Refusal {
    let message = format!("the server is older than {what}");
    let remedy = "`phux upgrade` replaces it, and what runs in it goes on";
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// `what` was in 1.x and does not come back. `instead` is how the same is done.
pub(crate) fn gone(what: &str, instead: &str) -> Refusal {
    let message = format!("{what} is gone in phux 2.0");
    Refusal::new(codes::UNSUPPORTED_SERVER, message, instead, EXIT_USAGE)
}

/// `what` 1.x has, and 2.0 has nothing for it. `instead` helps until it has, or
/// is empty.
pub(super) fn only_in_one(what: &str, instead: &str) -> Refusal {
    let message = format!("{what} is not in phux 2.0 yet");
    let back = concat!("`", back_to_one!(), "` goes back to phux 1.x, which has it");
    let remedy = if instead.is_empty() {
        back.to_owned()
    } else {
        format!("{instead}; {back}")
    };
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// `--acp`, which starts an agent without a terminal.
pub(super) fn no_acp() -> Refusal {
    only_in_one("`--acp`", "leave it out: the agent gets a terminal")
}

/// Refuse the first flag that was given, of those that do nothing on a 2.0
/// server. With each is what to do instead.
pub(super) fn without(flags: &[(&str, bool, &str)]) -> Result<(), Refusal> {
    let given = flags.iter().find(|(_, given, _)| *given);
    given.map_or(Ok(()), |(flag, _, instead)| {
        Err(not_here(&format!("`{flag}`"), instead))
    })
}

/// A whole command that a 2.0 server does not have.
pub(super) fn no_command(command: &Command) -> Refusal {
    let (name, instead) = match command {
        Command::Api(_) => (
            "api",
            "`phux --capabilities --json` lists what this phux does, and `phux resource methods TARGET` what a block does",
        ),
        Command::Credentials(_) => return only_in_one("`phux credentials`", ""),
        Command::Doctor(_) => (
            "doctor --reboot",
            "after a restart, `phux restore --dry-run` says what waits to be started again",
        ),
        Command::Fleet(_) => (
            "fleet",
            "`phux pair --only BLOCK --may start` lets another computer start one command here, and `phux ls --all` shows what runs on the others",
        ),
        Command::Pane(_) => (
            "pane",
            "`phux://pane/@N` is the link, with the number that `phux ls NAME` shows",
        ),
        Command::Perf(_) => (
            "perf",
            "`phux status` says how the server is, and `phux doctor` looks for what is wrong",
        ),
        Command::Process(_) => (
            "process",
            "`phux spawn --retain -- COMMAND` runs a program in a terminal that stays when it ends, `phux snapshot` reads what it said, and `phux kill` ends it",
        ),
        Command::Terminal(_) => ("terminal", ONCE),
        _ => return not_here("this command", ""),
    };
    gone(&format!("`phux {name}`"), instead)
}

/// The same for a part of `phux agent`: those that show something other than a
/// terminal.
pub(super) fn no_agent_command(action: &AgentAction) -> Refusal {
    match action {
        AgentAction::Doc(_) => gone("`phux agent doc`", SHOWS),
        AgentAction::App { .. } => only_in_one(
            "`phux agent app`",
            "`phux spawn --help` says how to start the program; it opens its own window",
        ),
        AgentAction::Display(_) => only_in_one(
            "`phux agent display`",
            "`phux spawn --help` says how to start the program; its windows open on your screen",
        ),
        AgentAction::QuestionReceipt(_) => gone("`phux agent question-receipt`", ASKED),
        AgentAction::RespondQuestion(_) => gone("`phux agent respond-question`", ASKED),
        AgentAction::Tree { action } => no_tree_command(action),
        AgentAction::Surface { action } => no_surface_command(action),
        _ => not_here("this command", ""),
    }
}

/// How a question is read and answered.
const ASKED: &str = "`phux agent questions TARGET` lists what is asked, and `phux agent answer --help` says how to answer";

const SHOWS: &str = "`phux show --help` says how to show a file or a page as a tile";

/// What a program did that sent its own trees and pictures.
const CREATES: &str = "`phux creator run --help` says how a program shows blocks of its own";

const SNAPSHOT: &str = "`snapshot` prints what is there now";

pub(super) fn no_tree_command(action: &TreeAction) -> Refusal {
    let (name, instead) = match action {
        TreeAction::Open(_) => ("open", CREATES),
        TreeAction::Publish(_) => ("publish", CREATES),
        TreeAction::Mirror(_) => return only_in_one("`phux agent tree mirror`", ""),
        TreeAction::Click { .. } => (
            "click --pixel or --wait-until",
            "without them it activates the element, and `phux agent tree follow --until` waits",
        ),
        TreeAction::Follow { .. } => (
            "follow without --until",
            "with `--until TEXT` it waits for a text, and `snapshot` prints what is there now",
        ),
        // It is done where it is asked for.
        TreeAction::Snapshot { .. } => return not_here("this command", ""),
    };
    gone(&format!("`phux agent tree {name}`"), instead)
}

fn no_surface_command(action: &SurfaceAction) -> Refusal {
    let (name, instead) = match action {
        SurfaceAction::Open(_) => ("open", CREATES),
        SurfaceAction::Publish(_) => ("publish", CREATES),
        SurfaceAction::Follow(_) => ("follow", SNAPSHOT),
        SurfaceAction::Mirror(_) => return only_in_one("`phux agent surface mirror`", ""),
        SurfaceAction::Standing(_) => return only_in_one("`phux agent surface standing`", ""),
        SurfaceAction::Targets(_) => return only_in_one("`phux agent surface targets`", ""),
        SurfaceAction::Snapshot { .. } => return not_here("this command", ""),
    };
    gone(&format!("`phux agent surface {name}`"), instead)
}

/// `phux agent page mirror`.
pub(super) fn no_page_mirror() -> Refusal {
    let instead = "`phux spawn --app chrome --browser URL` opens a page";
    gone("`phux agent page mirror`", instead)
}

/// `phux resource execution`.
pub(super) fn no_execution() -> Refusal {
    let instead =
        "`phux resource wait TARGET` waits for the end of a program and says how it ended";
    gone("`phux resource execution`", instead)
}

/// `--share-only` of `phux host ticket` and `phux host join`.
pub(crate) fn no_share_only() -> Refusal {
    let instead = "`phux pair --only SHARE` on the computer that has the share prints a link to it alone, \
                   and `phux host add NAME --code LINK` on the other takes it";
    gone("`--share-only`", instead)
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
                    _ if failed.code == ErrorCode::NotFound => far::by_number().or(Some(LIST)),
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
            LinkError::Old => super::old::there(None),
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
