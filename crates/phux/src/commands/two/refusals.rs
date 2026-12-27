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
use crate::exit_codes::{EXIT_FAILURE, EXIT_UNREACHABLE, EXIT_USAGE};

/// Where to find what there is.
pub(super) const LIST: &str =
    "`phux ls` lists the sessions, and with the name of one what is in it";

/// Does what the JSON requests of 1.x were for. Those name arrangements and
/// activations, which 2.0 does not have.
const ONCE: &str = "`phux spawn --help` says how `--idempotency-key` opens a terminal only once, \
                    and `phux resource wait --help` how to wait for the end of its program";

/// Whether what was asked may have been done all the same.
pub(super) fn is_unknown(why: &Refusal) -> bool {
    let codes = [
        codes::OUTCOME_UNKNOWN,
        codes::SERVER_DISCONNECTED,
        codes::TIMEOUT,
    ];
    codes.contains(&why.err.code)
}

/// `what` is not done on a 2.0 server yet. `instead` does it until then, or is
/// empty.
pub(super) fn not_yet(what: &str, instead: &str) -> Refusal {
    let message = format!("{what} does not work on a phux 2.0 server yet");
    Refusal::new(codes::UNSUPPORTED_SERVER, message, instead, EXIT_USAGE)
}

/// `what` 1.x has, and 2.0 is to have. `instead` does it until then, or is
/// empty.
pub(crate) fn only_in_one(what: &str, instead: &str) -> Refusal {
    let message = format!("{what} is not in phux 2.0 yet");
    let back = "`phux channel stable` goes back to phux 1.x, which has it";
    let remedy = if instead.is_empty() {
        back.to_owned()
    } else {
        format!("{instead}; {back}")
    };
    Refusal::new(codes::UNSUPPORTED_SERVER, message, remedy, EXIT_USAGE)
}

/// Refuse the first flag that was given, of those that are not done on a 2.0
/// server yet. With each is what to do instead.
pub(super) fn without(flags: &[(&str, bool, &str)]) -> Result<(), Refusal> {
    let given = flags.iter().find(|(_, given, _)| *given);
    given.map_or(Ok(()), |(flag, _, instead)| {
        Err(not_yet(&format!("`{flag}`"), instead))
    })
}

/// A whole command that is not done on a 2.0 server yet.
pub(super) fn no_command(command: &Command) -> Refusal {
    let (name, instead) = match command {
        Command::Api(_) => ("api", ONCE),
        Command::Chat(_) => ("chat", "`phux mail --help` is for agents on this computer"),
        Command::Credentials(_) => ("credentials", ""),
        Command::Doctor(_) => (
            "doctor --reboot",
            "after a restart, `phux restore --dry-run` says what waits to be started again",
        ),
        Command::Fleet(_) => (
            "fleet",
            "`phux pair --only BLOCK --may start` lets another computer start one command here",
        ),
        Command::Mission(_) => ("mission", ""),
        Command::NotifyMode(_) => (
            "notify-mode",
            "`phux config set notifications.mode off` is for all blocks at once",
        ),
        Command::Organize(_) => (
            "organize",
            "`phux mv --help` says how to move one block to another session",
        ),
        Command::Pane(_) => (
            "pane",
            "`phux://pane/@N` is the link, with the number that `phux ls NAME` shows; `phux rename --help` says how to name it",
        ),
        Command::Perf(_) => ("perf", "`phux status` says how the server is"),
        Command::Process(_) => (
            "process",
            "`phux spawn --help` says how to run a program in a block",
        ),
        Command::Project(_) => (
            "project",
            "`phux new --help` says how to begin a session in a folder",
        ),
        Command::Share(_) => ("share", ""),
        Command::Terminal(_) => ("terminal", ONCE),
        _ => return not_yet("this command", ""),
    };
    only_in_one(&format!("`phux {name}`"), instead)
}

/// The same for a part of `phux agent`: those that show something other than a
/// terminal.
pub(super) fn no_agent_command(action: &AgentAction) -> Refusal {
    let shows = "`phux spawn --help` says how to show a file in a program of your choice";
    let (name, instead) = match action {
        AgentAction::Doc(_) => ("doc", shows),
        AgentAction::App { .. } => (
            "app",
            "`phux spawn --help` says how to start the program; it opens its own window",
        ),
        AgentAction::Display(_) => (
            "display",
            "`phux spawn --help` says how to start the program; its windows open on your screen",
        ),
        AgentAction::QuestionReceipt(_) => ("question-receipt", ASKED),
        AgentAction::RespondQuestion(_) => ("respond-question", ASKED),
        AgentAction::Tree { action } => return no_tree_command(action),
        AgentAction::Surface { action } => return no_surface_command(action),
        _ => return not_yet("this command", ""),
    };
    only_in_one(&format!("`phux agent {name}`"), instead)
}

/// How a question is read and answered.
const ASKED: &str = "`phux agent questions TARGET` lists what is asked, and `phux agent answer --help` says how to answer";

const SNAPSHOT: &str = "`snapshot` prints what is there now";

pub(super) fn no_tree_command(action: &TreeAction) -> Refusal {
    let (name, instead) = match action {
        TreeAction::Open(_) => ("open", ""),
        TreeAction::Publish(_) => ("publish", ""),
        TreeAction::Mirror(_) => ("mirror", ""),
        TreeAction::Click { .. } => (
            "click --pixel or --wait-until",
            "without them it activates the element, and `phux agent tree follow --until` waits",
        ),
        TreeAction::Follow { .. } => ("follow without --until", SNAPSHOT),
        TreeAction::Snapshot { .. } => ("snapshot", ""),
    };
    only_in_one(&format!("`phux agent tree {name}`"), instead)
}

fn no_surface_command(action: &SurfaceAction) -> Refusal {
    let (name, instead) = match action {
        SurfaceAction::Open(_) => ("open", ""),
        SurfaceAction::Publish(_) => ("publish", ""),
        SurfaceAction::Mirror(_) => ("mirror", ""),
        SurfaceAction::Standing(_) => ("standing", ""),
        SurfaceAction::Targets(_) => ("targets", ""),
        SurfaceAction::Follow(_) => ("follow", SNAPSHOT),
        SurfaceAction::Snapshot { .. } => ("snapshot", ""),
    };
    only_in_one(&format!("`phux agent surface {name}`"), instead)
}

/// `phux resource execution`.
pub(super) fn no_execution() -> Refusal {
    only_in_one("`phux resource execution`", ONCE)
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
            LinkError::Io(_) | LinkError::Over(_) | LinkError::Dismissed => {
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
