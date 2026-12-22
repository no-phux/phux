//! Organization commands over one CLI or MCP connection (`docs/organization.md`).
//! Every 1.x server advertises `features_ext.ORGANIZATION`.
//!
//! Every mutating command carries a fresh [`OperationId`] unless the caller supplies one, and a connection
//! that drops after the command was sent reports
//! [`OrgError::OutcomeUnknown`] with that id, so the caller can resend the
//! same id on a new connection or reconcile from [`fetch`].
//!
//! Compare-and-swap edits (moves, relaunch, Intake resolve, arrangement
//! replace) re-read the records they name and retry when the server answers
//! `CONFLICT`, at most [`MAX_CAS_ATTEMPTS`] times. Removes, deletes,
//! renames, and lifetime changes carry no revision: one round trip each.
//!
//! These are the operations behind `phux rm`, `relaunch`, `restore`, `mv`,
//! bulk move, undo, and Intake resolve; the CLI and MCP adapters own
//! selector parsing and rendering.

use phux_protocol::caps::{ServerFeatureExt, ServerFeatureExt2};
use phux_protocol::ids::{OperationId, ResourceKind};
use phux_protocol::wire::frame::{
    Command, CommandResult, CommandValue, Committed, ErrorCode, Refusal,
};

use crate::attach::AttachError;
use crate::attach::connection::Connection;
use crate::state::Degradation;

pub use phux_client_core::org_ops::{OrgOutcome, is_inactive, live_target, refusal_sentence};
pub use phux_client_runtime::control::mint_operation;

mod edit;
mod inventory;
mod relaunch_approval;
pub use relaunch_approval::{approve_relaunch, prepare_relaunch};
mod requests;
pub use requests::{OrganizeRequest, RelaunchRequest, RmRequest};
mod session_workflows;
mod verbs;

pub use inventory::{
    KeyMatch, KeyNames, OrgInventory, StoppedPane, arrangement, fetch, fetch_from_socket,
};
pub use session_workflows::{
    attach_target_for_receipt, create_session, ensure_session, session_inventory_for_receipt,
};
pub use verbs::{
    BatchResult, create_resource, delete_session, inbox_resolve, intake_resolve, lock_group,
    move_many, move_resource, relaunch, remove_resource, rename_resource,
    replace_arrangement_of_member, replace_session_arrangement, restore, restore_session_on,
    set_session_project, tab_lock_supported, terminate, undo,
};

/// Most attempts a compare-and-swap edit makes before reporting the
/// conflict.
pub const MAX_CAS_ATTEMPTS: u32 = 4;

/// Records requested per `GET_ORGANIZATION` page.
const PAGE_SIZE: u32 = 512;

/// Most pages one [`fetch`] reads before giving up on a runaway cursor.
const MAX_PAGES: usize = 4096;

/// Why an organization request did not succeed.
#[derive(Debug, thiserror::Error)]
pub enum OrgError {
    /// A capability required by this organization workflow is absent; nothing sent.
    #[error("the server does not support the requested organization workflow")]
    Unsupported,
    /// The server refused the command and nothing changed.
    #[error("{}", refusal_sentence(.0))]
    Refused(Refusal),
    /// The server answered with a legacy `ERROR`.
    #[error("{message}")]
    Server {
        /// The wire error code.
        code: ErrorCode,
        /// The server's message.
        message: String,
    },
    /// The reply had a shape this command never produces.
    #[error("unexpected reply: {0}")]
    Unexpected(String),
    /// No trustworthy outcome was received after a possible send. It may
    /// have committed; reconcile before considering a retained identical retry.
    #[error("the operation outcome could not be confirmed; reconcile before retrying")]
    OutcomeUnknown {
        /// The operation to resend or reconcile.
        operation: Option<OperationId>,
    },
    /// No record matches the target.
    #[error("no such record: {0}")]
    NotFound(String),
    /// A key prefix matches more than one record.
    #[error("key prefix {prefix:?} is ambiguous: {}", candidates.join(", "))]
    Ambiguous {
        /// The prefix as typed.
        prefix: String,
        /// The matching keys.
        candidates: Vec<String>,
    },
    /// Transport or decode failure before the command was sent.
    #[error(transparent)]
    Attach(AttachError),
}

impl OrgError {
    /// The refusal, when the server refused.
    #[must_use]
    pub const fn refusal(&self) -> Option<&Refusal> {
        match self {
            Self::Refused(refusal) => Some(refusal),
            _ => None,
        }
    }

    /// Recovery facts preserved from this typed failure. Unknown identities stay absent.
    #[must_use]
    pub fn recovery(&self) -> crate::recovery::Recovery {
        use crate::recovery::{EffectCertainty, NextAction, Recovery, ScopeKind};
        let operation = match self {
            Self::OutcomeUnknown { operation } => operation.map(OperationId::to_hex),
            _ => None,
        };
        let certainty = match self {
            Self::Unsupported | Self::Refused(_) | Self::NotFound(_) | Self::Ambiguous { .. } => {
                EffectCertainty::NotApplied
            }
            _ => EffectCertainty::Unknown,
        };
        Recovery::new(
            ScopeKind::OrganizationAuthority,
            operation,
            certainty,
            NextAction::Reconcile,
        )
    }

    /// A stable lowercase code for `--json` output.
    #[must_use]
    pub const fn code(&self) -> &'static str {
        self.api_code().as_str()
    }

    /// Typed code used by public workflow error DTOs and their schemas.
    #[must_use]
    pub const fn api_code(&self) -> phux_protocol::api::ErrorCode {
        use phux_protocol::api::ErrorCode as C;
        match self {
            Self::Unsupported => C::Unsupported,
            Self::Refused(refusal) => C::from_refusal(refusal),
            Self::Server { .. } => C::ServerError,
            Self::Unexpected(_) => C::UnexpectedReply,
            Self::OutcomeUnknown { .. } => C::OutcomeUnknown,
            Self::NotFound(_) => C::NoSuchTarget,
            Self::Ambiguous { .. } => C::SelectorNotSingle,
            Self::Attach(_) => C::Transport,
        }
    }
}

/// Send one organization command and classify its reply.
///
/// # Errors
///
/// [`OrgError::Unsupported`] with nothing sent when a required capability
/// is absent; [`OrgError::OutcomeUnknown`]
/// after any transport/decode failure following a possible mutating send.
/// Read-only requests retain their ordinary transport errors.
pub async fn request(
    conn: &mut Connection,
    request_id: u32,
    command: Command,
) -> Result<(OrgOutcome, Degradation), OrgError> {
    let required_ext2 = match &command {
        Command::SessionEnsure { .. } => Some(ServerFeatureExt2::SessionEnsure),
        // An older server would skip the field and keep no screen.
        Command::ResourceCreate {
            retain_secs: Some(_),
            ..
        } => Some(ServerFeatureExt2::CreateRetain),
        Command::ProcessStop { .. }
        | Command::ResourceCreate {
            kind: ResourceKind::Process,
            ..
        } => Some(ServerFeatureExt2::Process),
        _ => None,
    };
    if (command.is_organization()
        && !conn
            .server_features_ext()
            .contains(ServerFeatureExt::Organization))
        || required_ext2.is_some_and(|feature| !conn.server_features_ext2().contains(feature))
    {
        return Err(OrgError::Unsupported);
    }
    if matches!(
        &command,
        Command::ResourceCreate {
            placement: Some(_),
            ..
        }
    ) && !conn
        .server_features_ext()
        .contains(ServerFeatureExt::CreatePlacement)
    {
        return Err(OrgError::Unsupported);
    }
    let operation = command.idempotency_key().copied();
    let receipt_operation = operation.filter(|_| command.is_organization());
    let expected = phux_client_core::org_ops::OrgReplyExpectation::for_command(&command);
    match conn.request(request_id, command).await {
        Ok(reply) => {
            let (result, interleaved) = reply.into_parts();
            let outcome = expected.classify(&result);
            Ok((
                checked_outcome(outcome, receipt_operation)?,
                Degradation::from_interleaved(&interleaved),
            ))
        }
        Err(_) if operation.is_some() => Err(OrgError::OutcomeUnknown { operation }),
        Err(AttachError::Disconnected) => Err(OrgError::OutcomeUnknown { operation }),
        Err(err) => Err(OrgError::Attach(err)),
    }
}

/// Send a mutating command and return its receipt.
///
/// # Errors
///
/// [`request`]'s errors, plus [`OrgError::Refused`] / [`OrgError::Server`]
/// for a refusal and [`OrgError::Unexpected`] for another reply shape.
pub async fn commit(
    conn: &mut Connection,
    request_id: u32,
    command: Command,
) -> Result<Committed, OrgError> {
    let operation = command.idempotency_key().copied();
    match request(conn, request_id, command).await?.0 {
        OrgOutcome::Committed(committed) => {
            if operation.is_some_and(|operation| operation != committed.operation) {
                return Err(OrgError::OutcomeUnknown { operation });
            }
            Ok(*committed)
        }
        OrgOutcome::Unknown { .. } | OrgOutcome::Accepted => {
            Err(OrgError::OutcomeUnknown { operation })
        }
        other => Err(outcome_error(other)),
    }
}

/// Send a command the server answers `ACCEPTED` (its effects follow as
/// events).
pub async fn accept(
    conn: &mut Connection,
    request_id: u32,
    command: Command,
) -> Result<(), OrgError> {
    match request(conn, request_id, command).await?.0 {
        OrgOutcome::Accepted | OrgOutcome::Committed(_) => Ok(()),
        other => Err(outcome_error(other)),
    }
}

/// Send one read-only `command` gated on `feature` and parse its JSON answer.
/// `unexpected` is the [`OrgError::Unexpected`] text for another reply shape.
///
/// # Errors
///
/// [`OrgError::Unsupported`] with nothing sent when `feature` is absent, the
/// transport, a refusal, or a non-JSON answer.
pub(crate) async fn request_json(
    conn: &mut Connection,
    feature: ServerFeatureExt,
    command: Command,
    unexpected: &str,
) -> Result<serde_json::Value, OrgError> {
    if !conn.server_features_ext().contains(feature) {
        return Err(OrgError::Unsupported);
    }
    let reply = conn.request(1, command).await.map_err(OrgError::Attach)?;
    match reply.into_parts().0 {
        CommandResult::OkWith(CommandValue::Json(text)) => {
            serde_json::from_str(&text).map_err(|error| OrgError::Unexpected(error.to_string()))
        }
        CommandResult::Error { code, message } => Err(OrgError::Server { code, message }),
        _ => Err(OrgError::Unexpected(unexpected.to_owned())),
    }
}

/// One finished organization edit: what `phux rm|relaunch --json` print and
/// `phux_rm`/`phux_relaunch` return.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct CommittedDocument<'a> {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The verb that made the edit.
    pub verb: &'a str,
    /// The target as given.
    pub target: &'a str,
    /// The record's key, as the shortest unique `^` prefix.
    pub key: &'a str,
    /// The primary record's resulting revision.
    pub revision: u64,
    /// The pane a started execution runs in.
    pub terminal_id: Option<String>,
}

impl<'a> CommittedDocument<'a> {
    /// The document for `committed`.
    #[must_use]
    pub fn new(verb: &'a str, target: &'a str, key: &'a str, committed: &Committed) -> Self {
        Self {
            schema_version: crate::agent::document::V1,
            verb,
            target,
            key,
            revision: committed.revision.get(),
            terminal_id: committed
                .target
                .as_ref()
                .map(|live| crate::selector::format_terminal_id(&live.resource)),
        }
    }
}

/// Keep ambiguous or foreign acknowledgements uncertain for every mutation caller,
/// including session creation paths that inspect the raw organization outcome.
fn checked_outcome(
    outcome: OrgOutcome,
    operation: Option<OperationId>,
) -> Result<OrgOutcome, OrgError> {
    match &outcome {
        OrgOutcome::Unknown { .. } if operation.is_some() => {
            Err(OrgError::OutcomeUnknown { operation })
        }
        _ => Ok(outcome),
    }
}

fn outcome_error(outcome: OrgOutcome) -> OrgError {
    match outcome {
        OrgOutcome::Refused(refusal) => OrgError::Refused(refusal),
        OrgOutcome::Error { code, message } => OrgError::Server { code, message },
        OrgOutcome::Unknown { reason } | OrgOutcome::NotSent { reason } => {
            OrgError::Unexpected(reason)
        }
        other => OrgError::Unexpected(format!("{other:?}")),
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod recovery_tests;
