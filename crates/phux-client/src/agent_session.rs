//! The `AgentSession` resource from the client side (ADR-0103).
//!
//! [`open`] is `SPAWN_RESOURCE` with a kinded body, [`close`] is
//! `KILL_RESOURCE`, [`emit`] is `APPEND_RESOURCE_OUTPUT` of JSONL records,
//! and [`log`] is an observer attach whose bootstrap carries the retained
//! records, then live `RESOURCE_OUTPUT` under `follow`.

use serde::{Deserialize, Serialize};

use phux_protocol::ids::ResourceId;

use crate::attach::AttachError;

/// The closed `AgentEventsJsonlV1` record `type` vocabulary (v1), checked
/// client-side so a typo writes nothing.
pub const EVENT_TYPES: &[&str] = &[
    "session_start",
    "prompt",
    "tool_start",
    "tool_end",
    "notification",
    "ask",
    "stop",
    "session_end",
    "state",
    "provider_raw",
];

/// Largest encoded record (one JSON object plus its newline) the server
/// accepts; the kernel's reader enforces the same ceiling.
pub use phux_client_core::session::agent_stream::MAX_RECORD_BYTES;

mod log;
#[cfg(test)]
use log::{Absorbed, Reader};

/// One retained or live record of an agent session's stream, exactly as the
/// wire carries it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentEventRecord {
    /// Dense, server-assigned per-session counter.
    pub seq: u64,
    /// The server's clock at append, milliseconds since the Unix epoch.
    pub ts_ms: u64,
    /// One of [`EVENT_TYPES`] (open here, so a newer word still decodes).
    #[serde(rename = "type")]
    pub kind: String,
    /// The producer's payload, a JSON object.
    #[serde(default)]
    pub data: serde_json::Value,
}

/// One record to append: the caller's half of an [`AgentEventRecord`]. The
/// server stamps `seq` and `ts_ms`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmitRecord {
    kind: String,
    data: serde_json::Map<String, serde_json::Value>,
}

impl EmitRecord {
    /// Build a record, refusing a `type` outside [`EVENT_TYPES`] or a `data`
    /// that is not a JSON object, and a record over [`MAX_RECORD_BYTES`].
    ///
    /// # Errors
    ///
    /// [`AgentSessionError::RecordInvalid`] naming what is wrong.
    pub fn new(kind: &str, data: serde_json::Value) -> Result<Self, AgentSessionError> {
        if !EVENT_TYPES.contains(&kind) {
            return Err(AgentSessionError::RecordInvalid(format!(
                "'{kind}' is not an AgentEventsJsonlV1 record type; use one of {}",
                EVENT_TYPES.join(", ")
            )));
        }
        let serde_json::Value::Object(data) = data else {
            return Err(AgentSessionError::RecordInvalid(
                "record data must be a JSON object".to_owned(),
            ));
        };
        let record = Self {
            kind: kind.to_owned(),
            data,
        };
        let encoded = record.encode_line();
        if encoded.len() > MAX_RECORD_BYTES {
            return Err(AgentSessionError::RecordInvalid(format!(
                "record is {} bytes; the ceiling is {MAX_RECORD_BYTES}",
                encoded.len()
            )));
        }
        Ok(record)
    }

    /// The record `type`.
    #[must_use]
    pub fn kind(&self) -> &str {
        &self.kind
    }

    /// One JSONL line; `seq` and `ts_ms` are the server's to assign.
    #[must_use]
    pub fn encode_line(&self) -> Vec<u8> {
        let object = serde_json::json!({ "type": self.kind, "data": self.data });
        let mut line = serde_json::to_vec(&object).unwrap_or_default();
        line.push(b'\n');
        line
    }
}

/// Why an agent session verb did not succeed; one variant per refusal so
/// the CLI maps codes without parsing messages.
#[derive(Debug, thiserror::Error)]
pub enum AgentSessionError {
    /// The server refused the `AgentSession` kind.
    #[error(
        "server does not advertise RESOURCE_KINDS, so agent sessions do not exist there; \
         upgrade the server"
    )]
    Unsupported,
    /// The Terminal has no live `AgentSession` child.
    #[error("{terminal} has no live agent session")]
    NoSession {
        /// The Terminal that was addressed.
        terminal: ResourceId,
    },
    /// The Terminal has more than one live `AgentSession` child; address one
    /// directly.
    #[error("{terminal} has {} live agent sessions: {}", candidates.len(), render_ids(candidates))]
    AmbiguousSession {
        /// The Terminal that was addressed.
        terminal: ResourceId,
        /// Every live child, in snapshot order.
        candidates: Vec<ResourceId>,
    },
    /// The resource exists but is not the kind the operation needs.
    #[error("{resource} is a {actual} resource, not {expected}")]
    WrongKind {
        /// The resource that was addressed.
        resource: ResourceId,
        /// The kind the operation needed (`terminal` / `agent_session`).
        expected: &'static str,
        /// The kind it is.
        actual: String,
    },
    /// `open` named a parent the server does not hold.
    #[error("parent {parent} not found on the server")]
    ParentNotFound {
        /// The parent that was named.
        parent: ResourceId,
    },
    /// `open` named a parent that is not a Terminal-kind resource.
    #[error("parent {parent} is not a Terminal, so it cannot host an agent session")]
    ParentKindMismatch {
        /// The parent that was named.
        parent: ResourceId,
    },
    /// A record is not a valid `AgentEventsJsonlV1` record. Nothing written.
    #[error("record invalid: {0}")]
    RecordInvalid(String),
    /// This connection may not feed the session: it is not a local
    /// (socket or localhost) connection, or the stream is SDK-owned.
    #[error("this connection may not append to {resource}: {message}")]
    NotProducer {
        /// The session that was addressed.
        resource: ResourceId,
        /// The server's diagnostic naming which rule refused the append.
        message: String,
    },
    /// The append exceeded a ceiling: the per-call bound, or the session's
    /// retained ring. Nothing written.
    #[error("overflow: {0}")]
    Overflow(String),
    /// The server refused for another reason; the message is its diagnostic.
    #[error("refused: {0}")]
    Refused(String),
    /// The server answered an `open` but this build could not read whether
    /// it created the session: it may exist. Not a refusal; a blind retry
    /// could open a second one.
    #[error("outcome unknown: {0}; the agent session may exist, check `phux ls` before retrying")]
    OutcomeUnknown(String),
    /// Transport or protocol failure.
    #[error(transparent)]
    Transport(#[from] AttachError),
}

fn render_ids(ids: &[ResourceId]) -> String {
    ids.iter()
        .map(crate::selector::format_terminal_id)
        .collect::<Vec<_>>()
        .join(", ")
}

#[cfg(test)]
mod tests;
