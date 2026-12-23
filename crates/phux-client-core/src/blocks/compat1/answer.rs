//! What a 1.x server said, in the words a 2.0 server uses for the same.

use phux_core::block::{BlockKey, TabKey};
use phux_protocol::wire::frame::{CommandResult, CommandValue, Committed, ErrorCode, Refusal};

use super::keys::revision;
use crate::blocks::outcome::{NotDone, Refused};

/// What one command came to.
pub(super) enum Said {
    /// Done, with the receipt if there is one.
    Done(Option<Box<Committed>>),
    /// The value that was asked for.
    Value(Box<CommandValue>),
    /// Something it names has changed since.
    Changed(Box<Refused>),
    /// Not done.
    Not(NotDone),
}

pub(super) fn said(result: CommandResult) -> Said {
    match result {
        CommandResult::Ok | CommandResult::Accepted { .. } => Said::Done(None),
        CommandResult::OkWith(CommandValue::Committed(done)) => Said::Done(Some(done)),
        CommandResult::OkWith(value) => Said::Value(Box::new(value)),
        CommandResult::Refused(why @ Refusal::Conflict { .. }) => Said::Changed(refusal(&why)),
        CommandResult::Refused(Refusal::Unknown { .. }) => Said::Not(NotDone::Unknown),
        CommandResult::Refused(why) => Said::Not(NotDone::Refused(refusal(&why))),
        CommandResult::Error { code, message } => Said::Not(error(code, message)),
        // Not one this build can read.
        _ => Said::Not(NotDone::Unknown),
    }
}

fn error(code: ErrorCode, message: String) -> NotDone {
    let word = match code {
        // These don't say whether it happened.
        ErrorCode::Unknown(_) | ErrorCode::InternalError => return NotDone::Unknown,
        _ if locked(&message) => "tab_locked",
        ErrorCode::PermissionDenied => "not_allowed",
        ErrorCode::Unsupported | ErrorCode::UnsupportedSatelliteRoute => NOT_HERE,
        ErrorCode::SessionNotFound | ErrorCode::TerminalNotFound | ErrorCode::NotFound => {
            "not_found"
        }
        ErrorCode::SatelliteUnreachable => "host_unreachable",
        ErrorCode::Unavailable => "unavailable",
        ErrorCode::InvalidCommand => "invalid",
        _ => "refused",
    };
    NotDone::Refused(no(word, message))
}

fn refusal(why: &Refusal) -> Box<Refused> {
    let (word, message) = match why {
        Refusal::Unauthorized { .. } => ("not_allowed", "you may not do that".to_owned()),
        Refusal::NotFound => ("not_found", "that is not here any more".to_owned()),
        Refusal::Conflict { current } => {
            let current = revision(*current);
            ("changed", format!("changed: current revision {current}"))
        }
        Refusal::Stale { .. } => ("not_the_current_run", "not the current run".to_owned()),
        Refusal::NotEmpty { members } => (
            "still_running",
            format!("the session still has {members} in it"),
        ),
        Refusal::Unsupported { capability } => {
            (NOT_HERE, format!("this server does not know {capability}"))
        }
        Refusal::InvalidArgument { reason, .. } if locked(reason) => ("tab_locked", reason.clone()),
        Refusal::InvalidArgument { field, reason } => ("invalid", format!("{field}: {reason}")),
        Refusal::NameTaken => ("name_taken", "another session has this name".to_owned()),
        Refusal::ExecutionUncertain => (
            "may_be_running",
            "it may still be running where nobody can see it".to_owned(),
        ),
        Refusal::DuplicateOperation => (
            "operation_reused",
            "this request id was already used for something else".to_owned(),
        ),
        Refusal::StoreFailure { reason } => ("unavailable", reason.clone()),
        other => ("refused", other.as_str().to_owned()),
    };
    no(word, message)
}

/// 1.x has no word of its own for it.
fn locked(message: &str) -> bool {
    message.ends_with("is locked; unlock it first")
}

const NOT_HERE: &str = "not_on_this_server";

/// A refusal this side makes.
pub(super) fn no(reason: &str, message: impl Into<String>) -> Box<Refused> {
    Box::new(Refused {
        reason: reason.to_owned(),
        message: message.into(),
        ..Refused::default()
    })
}

/// What a 1.x server has no way to do.
pub(super) fn not_here() -> Box<Refused> {
    no(NOT_HERE, "the server is too old for that; update it first")
}

pub(super) fn not_found(what: &str) -> Box<Refused> {
    no("not_found", what)
}

pub(super) fn no_block(block: BlockKey) -> Box<Refused> {
    not_found(&format!("block {block} is not here any more"))
}

pub(super) fn tab_locked(tab: TabKey) -> Box<Refused> {
    Box::new(Refused {
        tabs: vec![tab],
        ..*no("tab_locked", "the tab is locked; unlock it first")
    })
}
