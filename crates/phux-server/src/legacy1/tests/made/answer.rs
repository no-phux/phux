//! What is asked of 1.x's rules, and why they refuse it.

use phux_core::{ActivationId, Op, OperationId, Revision, Verb};
use thiserror::Error;

/// Most resources one [`Op::ResourceMoveMany`] may move.
pub(crate) const MAX_MOVE_BATCH: usize = 256;

/// A command: the caller's operation id plus what to do.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Command {
    /// Caller-generated; a retry reuses it.
    pub(crate) operation: OperationId,
    /// What to do.
    pub(crate) op: Op,
}

/// Why a command was refused. Nothing was changed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub(crate) enum Refusal {
    /// The actor lacks the verb.
    #[error("unauthorized: needs {verb:?}")]
    Unauthorized {
        /// The verb required.
        verb: Verb,
    },
    /// A named record does not exist.
    #[error("not found")]
    NotFound,
    /// An expected revision is not current.
    #[error("conflict: current revision {current}")]
    Conflict {
        /// The current revision of the first mismatched record.
        current: Revision,
    },
    /// The named activation is not the current one, or not in a state the
    /// command acts on.
    #[error("stale activation")]
    Stale {
        /// The current activation, if any.
        current: Option<ActivationId>,
    },
    /// The session still has members.
    #[error("session has {members} members")]
    NotEmpty {
        /// How many.
        members: u32,
    },
    /// The command is not supported in this form.
    #[error("unsupported: {capability}")]
    Unsupported {
        /// What is missing.
        capability: String,
    },
    /// An argument is invalid.
    #[error("invalid {field}: {reason}")]
    InvalidArgument {
        /// Which argument.
        field: &'static str,
        /// Why.
        reason: String,
    },
    /// The name is already used by a live session.
    #[error("name taken")]
    NameTaken,
    /// A lost activation blocks removal or relaunch.
    #[error("execution uncertain: activation is lost")]
    ExecutionUncertain,
    /// The same operation id arrived with a different payload.
    #[error("duplicate operation id with a different payload")]
    DuplicateOperation,
}

impl Refusal {
    pub(super) fn invalid(field: &'static str, reason: impl Into<String>) -> Self {
        Self::InvalidArgument {
            field,
            reason: reason.into(),
        }
    }
}
