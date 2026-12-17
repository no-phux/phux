//! Coordinator failures. A refused write leaves the store as it was.
//!
//! The enum is closed: callers branch on the variant, not on message text.

use std::fmt;

/// Why a guard no longer holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StaleReason {
    /// The guard names another coordinator, epoch, activation, or token.
    Mismatched,
    /// The activation certificate's lease has expired.
    Expired,
}

impl fmt::Display for StaleReason {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Mismatched => "guard does not match the active activation",
            Self::Expired => "activation certificate has expired",
        })
    }
}

/// Why the external witness refused an activation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ActivationRefusal {
    /// A prior activation lease for this coordinator is still unexpired.
    LeaseActive,
    /// The proposed epoch does not exceed the witness's last granted epoch.
    EpochNotAdvancing,
    /// The certificate does not certify the exact request, or an activation
    /// sequence did not advance.
    CertificateMismatch,
    /// The certificate was already expired when it arrived.
    CertificateExpired,
    /// The witness is unreachable or refused without a more specific reason.
    Unavailable(String),
}

impl fmt::Display for ActivationRefusal {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LeaseActive => formatter.write_str("a prior activation lease is still active"),
            Self::EpochNotAdvancing => {
                formatter.write_str("authority epoch does not exceed the witness epoch")
            }
            Self::CertificateMismatch => {
                formatter.write_str("certificate does not certify the request")
            }
            Self::CertificateExpired => formatter.write_str("certificate is expired"),
            Self::Unavailable(reason) => write!(formatter, "witness unavailable: {reason}"),
        }
    }
}

impl std::error::Error for ActivationRefusal {}

/// Why a coordinator store operation failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The filesystem refused a create, lock, or permission change.
    #[error("coordinator store io: {0}")]
    Io(#[from] std::io::Error),
    /// A durability precondition (journal mode, permissions, integrity) failed.
    #[error("coordinator storage: {0}")]
    Storage(String),
    /// `SQLite` refused a statement.
    #[error("coordinator store: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// A stored JSON document did not encode or decode.
    #[error("coordinator store json: {0}")]
    Json(#[from] serde_json::Error),
    /// The file, a row, or an event breaks a store invariant.
    #[error("coordinator store corrupt: {0}")]
    Corrupt(String),
    /// `PRAGMA user_version` is newer than this binary reads.
    #[error("coordinator schema version {found} is newer than this binary reads ({supported})")]
    UnsupportedSchema {
        /// The version stored in the file.
        found: i64,
        /// The newest version this binary reads.
        supported: i64,
    },
    /// Another process holds the store lock.
    #[error("another process holds the coordinator store; try again")]
    Busy,
    /// The store is open but not activated; there is no authority guard yet.
    #[error("coordinator store is not activated")]
    NotActivated,
    /// The request's guard does not match the active activation.
    #[error("authority guard is stale: {0}")]
    StaleAuthority(StaleReason),
    /// The operation id was already admitted for another command or principal.
    #[error("operation {operation_id} was already admitted for a different command or principal")]
    OperationConflict {
        /// Hex operation id.
        operation_id: String,
    },
    /// The object is not at the revision the caller expected.
    #[error("{object} {id} is at revision {actual}, not {expected}")]
    RevisionConflict {
        /// Object kind.
        object: &'static str,
        /// Hex object id.
        id: String,
        /// Revision the caller expected.
        expected: u64,
        /// Revision stored now.
        actual: u64,
    },
    /// No object of that kind and id exists.
    #[error("{object} {id} was not found")]
    NotFound {
        /// Object kind.
        object: &'static str,
        /// Hex object id.
        id: String,
    },
    /// An object with that id already exists.
    #[error("{object} {id} already exists")]
    ObjectExists {
        /// Object kind.
        object: &'static str,
        /// Hex object id.
        id: String,
    },
    /// A precondition named the same object twice.
    #[error("duplicate precondition for {object} {id}")]
    DuplicatePrecondition {
        /// Object kind.
        object: &'static str,
        /// Hex object id.
        id: String,
    },
    /// The command is well formed but the object state forbids it now.
    #[error("{object}: {reason}")]
    Conflict {
        /// Object kind or noun the conflict concerns.
        object: &'static str,
        /// What is wrong with the current state.
        reason: String,
    },
    /// A typed command field is not a legal value.
    #[error("malformed {field}: {reason}")]
    Malformed {
        /// Field or command part.
        field: &'static str,
        /// What is wrong with it.
        reason: String,
    },
    /// A checked counter would wrap.
    #[error("coordinator {counter} would overflow")]
    CounterOverflow {
        /// Counter name.
        counter: &'static str,
    },
    /// A nonzero counter was given zero.
    #[error("coordinator {counter} must be nonzero")]
    InvalidCounter {
        /// Counter name.
        counter: &'static str,
    },
    /// An id is not the required hex form.
    #[error("invalid {kind} id: {text}")]
    InvalidId {
        /// Id type name.
        kind: &'static str,
        /// Refused text.
        text: String,
    },
    /// The operating system could not mint an id.
    #[error("could not mint an id: {0}")]
    Random(String),
    /// The witness refused an activation or relinquishment.
    #[error("activation refused: {0}")]
    ActivationRefused(#[from] ActivationRefusal),
    /// A bounded request asked for more than the hard cap.
    #[error("limit {requested} exceeds the maximum {max}")]
    LimitExceeded {
        /// Requested count.
        requested: u64,
        /// Hard maximum.
        max: u64,
    },
    /// The event cut names a position past the store's log.
    #[error("event cut {cut} is past the store's {latest}")]
    InvalidCut {
        /// Requested cut.
        cut: u64,
        /// Latest sequence in the log; `0` when the log is empty.
        latest: u64,
    },
}
