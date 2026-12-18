use super::digest::{CanonicalTlv, check_text, reference_bytes};
use super::*;

/// Closed command kind codes used in the digest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandKind {
    /// `CREATE_OBJECTIVE` (wire code 1).
    CreateObjective,
    /// Store-local decomposition of `START_RUN` (code `0x1000`).
    CreateRun,
    /// Store-local decomposition of `START_RUN` (code `0x1001`).
    CreateWorkSession,
    /// Store-local binding-open step for a successful `SPAWN` (code `0x1002`).
    OpenBinding,
    /// `END_BINDING` (wire code 10).
    EndBinding,
    /// Store-local signal raise (code `0x1003`).
    AddSignal,
    /// `CHANGE_RETENTION` (wire code 11).
    ChangeRetention,
}

impl CommandKind {
    /// The stable `u16` code digested as the command kind.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::CreateObjective => 1,
            Self::CreateRun => 0x1000,
            Self::CreateWorkSession => 0x1001,
            Self::OpenBinding => 0x1002,
            Self::EndBinding => 10,
            Self::AddSignal => 0x1003,
            Self::ChangeRetention => 11,
        }
    }
}

/// One typed coordinator command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Create an objective at revision 1 holding a schema-1 document.
    CreateObjective {
        /// Identity of the new objective.
        objective_id: ObjectiveId,
        /// Document schema; `1` in this slice.
        document_schema: u16,
        /// Canonical document text.
        document: String,
    },
    /// Create a run of an existing objective at revision 1, `Running`.
    CreateRun {
        /// Existing objective the run belongs to.
        objective_id: ObjectiveId,
        /// Identity of the new run.
        run_id: RunId,
        /// Attempt ordinal within the objective.
        attempt: u32,
    },
    /// Create a work session of an existing run at revision 1, `Active`.
    CreateWorkSession {
        /// Existing run the session belongs to.
        run_id: RunId,
        /// Identity of the new session.
        work_session_id: WorkSessionId,
    },
    /// Open an active binding on a session with an exact typed reference.
    OpenBinding {
        /// Existing work session to bind.
        work_session_id: WorkSessionId,
        /// Identity of the new binding.
        binding_id: BindingId,
        /// Exact reference to the terminal owner's resource.
        reference: BindingRef,
    },
    /// End an active binding and clear its session's active binding.
    EndBinding {
        /// Active binding to end.
        binding_id: BindingId,
        /// Why it ended.
        reason: BindingEndReason,
    },
    /// Raise an open signal on an existing work session.
    AddSignal {
        /// Existing work session the signal belongs to.
        work_session_id: WorkSessionId,
        /// Identity of the new signal.
        signal_id: SignalId,
        /// Closed signal kind.
        kind: SignalKind,
        /// Human message, at most 1 KiB.
        message: String,
    },
    /// Replace the retention policy.
    ChangeRetention {
        /// New floor.
        policy: RetentionPolicy,
    },
}

impl Command {
    /// The command's digest kind.
    #[must_use]
    pub const fn kind(&self) -> CommandKind {
        match self {
            Self::CreateObjective { .. } => CommandKind::CreateObjective,
            Self::CreateRun { .. } => CommandKind::CreateRun,
            Self::CreateWorkSession { .. } => CommandKind::CreateWorkSession,
            Self::OpenBinding { .. } => CommandKind::OpenBinding,
            Self::EndBinding { .. } => CommandKind::EndBinding,
            Self::AddSignal { .. } => CommandKind::AddSignal,
            Self::ChangeRetention { .. } => CommandKind::ChangeRetention,
        }
    }

    /// The object this command creates, if any.
    ///
    /// Operations that create no object (ending a binding, changing
    /// retention) leave their result tombstone deletable once the floor
    /// passes; the others keep it while the created object exists.
    pub(crate) fn created_object(&self) -> Option<ObjectRef> {
        match self {
            Self::CreateObjective { objective_id, .. } => Some(ObjectRef::from(*objective_id)),
            Self::CreateRun { run_id, .. } => Some(ObjectRef::from(*run_id)),
            Self::CreateWorkSession {
                work_session_id, ..
            } => Some(ObjectRef::from(*work_session_id)),
            Self::OpenBinding { binding_id, .. } => Some(ObjectRef::from(*binding_id)),
            Self::AddSignal { signal_id, .. } => Some(ObjectRef::from(*signal_id)),
            Self::EndBinding { .. } | Self::ChangeRetention { .. } => None,
        }
    }

    /// Reject fields outside their closed domain before admission.
    pub(crate) fn validate(&self) -> Result<(), Error> {
        match self {
            Self::CreateObjective {
                document_schema,
                document,
                ..
            } => {
                if *document_schema != 1 {
                    return Err(Error::Malformed {
                        field: "document_schema",
                        reason: format!("v0.1 accepts schema 1, not {document_schema}"),
                    });
                }
                check_text("document", document, 0, MAX_DOCUMENT_BYTES)
            }
            Self::CreateRun { .. } | Self::CreateWorkSession { .. } | Self::EndBinding { .. } => {
                Ok(())
            }
            Self::OpenBinding { reference, .. } => reference.validate(),
            Self::AddSignal { message, .. } => check_text("message", message, 1, MAX_MESSAGE_BYTES),
            Self::ChangeRetention { policy } => policy.validate(),
        }
    }

    /// The canonical payload bytes the digest covers.
    ///
    /// Field ids follow the spec §7 payload table in increasing order. No
    /// unknown extension fields are emitted by v0.1 encoders.
    pub(crate) fn canonical_payload(&self) -> Vec<u8> {
        let mut tlv = CanonicalTlv::new();
        match self {
            Self::CreateObjective {
                objective_id,
                document_schema,
                document,
            } => {
                tlv.bytes16(objective_id.as_bytes());
                tlv.u16(*document_schema);
                tlv.text(document);
            }
            Self::CreateRun {
                objective_id,
                run_id,
                attempt,
            } => {
                tlv.bytes16(objective_id.as_bytes());
                tlv.bytes16(run_id.as_bytes());
                tlv.u32(*attempt);
            }
            Self::CreateWorkSession {
                run_id,
                work_session_id,
            } => {
                tlv.bytes16(run_id.as_bytes());
                tlv.bytes16(work_session_id.as_bytes());
            }
            Self::OpenBinding {
                work_session_id,
                binding_id,
                reference,
            } => {
                tlv.bytes16(work_session_id.as_bytes());
                tlv.bytes16(binding_id.as_bytes());
                tlv.octets(&reference_bytes(reference));
            }
            Self::EndBinding { binding_id, reason } => {
                tlv.bytes16(binding_id.as_bytes());
                tlv.u8(reason.code());
            }
            Self::AddSignal {
                work_session_id,
                signal_id,
                kind,
                message,
            } => {
                tlv.bytes16(work_session_id.as_bytes());
                tlv.bytes16(signal_id.as_bytes());
                tlv.u16(kind.code());
                tlv.text(message);
            }
            Self::ChangeRetention { policy } => {
                tlv.u64(policy.operation_result_secs);
                tlv.u64(policy.event_bytes);
                tlv.u64(policy.artifact_bytes);
            }
        }
        tlv.finish()
    }
}

/// One client mutation: its operation identity, authenticated principal, the
/// typed command, and its revision preconditions.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandEnvelope {
    /// Client-chosen operation identity, keyed with the coordinator id.
    pub operation_id: OperationId,
    /// Authenticated principal the connection belongs to.
    pub principal: Principal,
    /// The closed typed command.
    pub command: Command,
    /// Revision preconditions, in any order. Duplicates are malformed.
    pub preconditions: Vec<Precondition>,
}
