//! Closed typed commands and the canonical operation digest.
//!
//! Command payloads are canonical field-tagged TLV per the archived wire
//! encoding appendix:
//! `varint field_id || u8 wire_type(4 = BYTES) || varint length || value`,
//! fields in increasing id order, values big-endian positional. Leaf strings
//! inside a field value use a `u32` big-endian length prefix.
//!
//! The digest is `SHA-256` over the domain separator, protocol `0.1`, the
//! command kind, the canonical payload, the sorted preconditions, and the
//! (empty) unknown envelope extensions. It excludes the request id, the
//! authority guard, the epoch, the fencing token, and the operation id.
//!
//! # Store-local command kinds
//!
//! `CommandKind` takes the wire codes from spec §7 where a typed command
//! matches one (`CREATE_OBJECTIVE=1`, `END_BINDING=10`, `CHANGE_RETENTION=11`).
//! The remaining typed commands in this storage slice are store-local
//! decomposition steps with no wire frame of their own yet: `START_RUN`
//! splits into `CreateRun` and `CreateWorkSession`, `OpenBinding` stands in
//! for a successful `SPAWN` effect completion, and `AddSignal` has no wire
//! command because signals are raised by execution. They carry codes in the
//! `0x1000` range so they never collide with the closed wire set; the wire
//! slice must map them before any digest leaves the process.

use serde::{Deserialize, Serialize};

use crate::error::Error;
use crate::id::{
    BindingId, IncarnationId, ObjectRevision, ObjectiveId, OperationId, Principal, RunId, SignalId,
    WorkSessionId,
};
use crate::witness::sha256;

mod digest;
mod envelope;
#[cfg(test)]
mod tests;
mod types;

pub use digest::{OperationDigest, operation_digest};
pub(crate) use digest::{canonical_preconditions, check_text};
pub use envelope::{Command, CommandEnvelope, CommandKind};
pub(crate) use types::RETENTION_OBJECT_ID;
pub use types::{
    BindingEndReason, BindingRef, MAX_DOCUMENT_BYTES, MAX_MESSAGE_BYTES, MAX_PRECONDITIONS,
    MAX_RESOURCE_ID_BYTES, ObjectKind, ObjectRef, Precondition, RetentionPolicy, SignalKind,
};
