use super::*;

/// Hard cap on preconditions on one command.
pub const MAX_PRECONDITIONS: usize = 64;
/// Longest objective document, in bytes.
pub const MAX_DOCUMENT_BYTES: usize = 64 * 1024;
/// Longest signal message, in bytes.
pub const MAX_MESSAGE_BYTES: usize = 1024;
/// Longest canonical L1 `ResourceId` in a binding reference, in bytes.
pub const MAX_RESOURCE_ID_BYTES: usize = 4 * 1024;

/// The fixed object id of the singleton retention policy under [`ObjectKind::Admin`].
pub(crate) const RETENTION_OBJECT_ID: [u8; 16] = *b"phux-retention-1";

/// Closed object kinds of the coordinator (spec §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObjectKind {
    /// Durable objective.
    Objective,
    /// One attempt at an objective.
    Run,
    /// One execution work session.
    WorkSession,
    /// Immutable binding of a work session to a terminal owner's resource.
    Binding,
    /// Artifact identity and revision stub; bulk content is elsewhere.
    Artifact,
    /// Signal raised against a work session.
    Signal,
    /// Durable operation record.
    Operation,
    /// Sealed evidence record.
    Evidence,
    /// Administrative record, including retention.
    Admin,
    /// Artifact manifest stub.
    ArtifactManifest,
}

impl ObjectKind {
    /// The stable `u16` code used in digests and stored rows.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::Objective => 1,
            Self::Run => 2,
            Self::WorkSession => 3,
            Self::Binding => 4,
            Self::Artifact => 5,
            Self::Signal => 6,
            Self::Operation => 7,
            Self::Evidence => 8,
            Self::Admin => 9,
            Self::ArtifactManifest => 10,
        }
    }

    /// The spelling used in errors and diagnostics.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Objective => "objective",
            Self::Run => "run",
            Self::WorkSession => "work session",
            Self::Binding => "binding",
            Self::Artifact => "artifact",
            Self::Signal => "signal",
            Self::Operation => "operation",
            Self::Evidence => "evidence",
            Self::Admin => "admin record",
            Self::ArtifactManifest => "artifact manifest",
        }
    }

    /// Decode a stored code.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] for an unknown code.
    pub fn from_code(code: u16) -> Result<Self, Error> {
        match code {
            1 => Ok(Self::Objective),
            2 => Ok(Self::Run),
            3 => Ok(Self::WorkSession),
            4 => Ok(Self::Binding),
            5 => Ok(Self::Artifact),
            6 => Ok(Self::Signal),
            7 => Ok(Self::Operation),
            8 => Ok(Self::Evidence),
            9 => Ok(Self::Admin),
            10 => Ok(Self::ArtifactManifest),
            _ => Err(Error::Corrupt(format!("unknown object kind {code}"))),
        }
    }
}

/// A typed reference to one durable object: kind plus 16 nonzero id bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ObjectRef {
    kind: ObjectKind,
    id: [u8; 16],
}

impl ObjectRef {
    /// Build a reference, refusing an all-zero id.
    ///
    /// # Errors
    ///
    /// [`Error::Malformed`] when `id` is all zeros.
    pub fn new(kind: ObjectKind, id: [u8; 16]) -> Result<Self, Error> {
        if id == [0; 16] {
            return Err(Error::Malformed {
                field: "object id",
                reason: "is all zeros".to_owned(),
            });
        }
        Ok(Self { kind, id })
    }

    /// The object kind.
    #[must_use]
    pub const fn kind(self) -> ObjectKind {
        self.kind
    }

    /// The 16 id bytes.
    #[must_use]
    pub const fn id_bytes(&self) -> &[u8; 16] {
        &self.id
    }

    /// The id as lowercase hex.
    #[must_use]
    pub fn id_hex(self) -> String {
        let mut out = String::with_capacity(32);
        for byte in self.id {
            out.push(char::from(b"0123456789abcdef"[usize::from(byte >> 4)]));
            out.push(char::from(b"0123456789abcdef"[usize::from(byte & 0x0f)]));
        }
        out
    }

    pub(crate) const fn retention() -> Self {
        Self {
            kind: ObjectKind::Admin,
            id: RETENTION_OBJECT_ID,
        }
    }
}

macro_rules! object_ref_from {
    ($id:ty, $kind:ident) => {
        impl From<$id> for ObjectRef {
            fn from(id: $id) -> Self {
                Self {
                    kind: ObjectKind::$kind,
                    id: *id.as_bytes(),
                }
            }
        }
    };
}

object_ref_from!(ObjectiveId, Objective);
object_ref_from!(RunId, Run);
object_ref_from!(WorkSessionId, WorkSession);
object_ref_from!(BindingId, Binding);
object_ref_from!(SignalId, Signal);

/// A typed revision precondition on one object.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Precondition {
    /// Object the precondition guards.
    pub object: ObjectRef,
    /// Revision the object must be at for the command to apply.
    pub expected_revision: ObjectRevision,
}

/// The exact typed binding reference an [`Command::OpenBinding`] creates.
///
/// There is no terminal heuristic here: no PID, title, cwd, host text,
/// ordinal, `StreamId`, or metadata string. A binding names the owning
/// authority's fingerprint, the owner incarnation, and the exact canonical L1
/// `ResourceId`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BindingRef {
    /// `SHA-256` fingerprint of the resource owner's authority.
    pub owner_authority_fingerprint: [u8; 32],
    /// Owner incarnation at bind time.
    pub owner_incarnation: IncarnationId,
    /// Canonical L1 `ResourceId` bytes, as UTF-8 text, at most 4 KiB.
    pub resource_id: String,
}

impl BindingRef {
    pub(super) fn validate(&self) -> Result<(), Error> {
        if self.owner_authority_fingerprint == [0; 32] {
            return Err(Error::Malformed {
                field: "owner_authority_fingerprint",
                reason: "is all zeros".to_owned(),
            });
        }
        check_text("resource_id", &self.resource_id, 1, MAX_RESOURCE_ID_BYTES)
    }
}

/// Why a binding ended (spec §7 `END_BINDING` reasons).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BindingEndReason {
    /// The bound work finished normally.
    Completed,
    /// The terminal owner or its incarnation was lost.
    OwnerLost,
    /// The work was cancelled.
    Cancelled,
    /// The bound work failed.
    Failed,
}

impl BindingEndReason {
    /// The stored `u8` code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Completed => 0,
            Self::OwnerLost => 1,
            Self::Cancelled => 2,
            Self::Failed => 3,
        }
    }

    /// Decode a stored code.
    ///
    /// # Errors
    ///
    /// [`Error::Corrupt`] for an unknown code.
    pub fn from_code(code: u8) -> Result<Self, Error> {
        match code {
            0 => Ok(Self::Completed),
            1 => Ok(Self::OwnerLost),
            2 => Ok(Self::Cancelled),
            3 => Ok(Self::Failed),
            _ => Err(Error::Corrupt(format!("unknown binding end reason {code}"))),
        }
    }
}

/// Closed signal kinds of the coordinator (spec §7).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignalKind {
    /// Execution could not proceed.
    ExecutionBlocked,
    /// Execution failed.
    ExecutionFailed,
    /// Evidence has a gap.
    EvidenceGap,
    /// A policy decision needs attention.
    Policy,
}

impl SignalKind {
    /// The stable `u16` code.
    #[must_use]
    pub const fn code(self) -> u16 {
        match self {
            Self::ExecutionBlocked => 1,
            Self::ExecutionFailed => 2,
            Self::EvidenceGap => 3,
            Self::Policy => 4,
        }
    }
}

/// Retention floor for operation results, events, and artifacts, in seconds
/// or bytes as named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RetentionPolicy {
    /// Minimum age of a final operation result before it may be tombstoned.
    pub operation_result_secs: u64,
    /// Event log byte budget retained. Stored; compaction is a later slice.
    pub event_bytes: u64,
    /// Artifact byte budget retained. Stored; compaction is a later slice.
    pub artifact_bytes: u64,
}

impl RetentionPolicy {
    pub(crate) fn validate(&self) -> Result<(), Error> {
        for (field, value) in [
            ("operation_result_secs", self.operation_result_secs),
            ("event_bytes", self.event_bytes),
            ("artifact_bytes", self.artifact_bytes),
        ] {
            if value == 0 {
                return Err(Error::Malformed {
                    field,
                    reason: "must be nonzero".to_owned(),
                });
            }
        }
        Ok(())
    }
}
