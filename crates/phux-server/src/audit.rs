//! `phux.audit/v1`: an append-only, hash-chained, ed25519-signed record of
//! who did what on this host (`docs/security.md#audit-log`).
//!
//! The server appends one JSON line per decision to
//! `$STATE/audit/audit.jsonl`. Each record's `hash` is the SHA-256 of its
//! canonical form (compact JSON, keys sorted at every level, `hash` and
//! `sig` omitted), `prev` is the previous record's `hash`, and `sig` is an
//! ed25519 signature over the 32 hash bytes. The file rotates at 64 MiB to
//! `audit.jsonl.1` .. `.4`; the chain runs on across files.
//!
//! Writing never blocks or fails a command: an error logs a warning and
//! counts in `audit.write_failures` (`GET_PERF`, `phux doctor`). The reader
//! half (`read_records`, [`verify_dir`]) needs no server.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::auth::ConnectionIdentity;

mod fold;
pub(crate) mod network;
mod reader;
mod sink;
mod writer;

pub use phux_config::AuditReads;
pub use reader::{Unreadable, VerifyFailure, VerifyReport, tail, verify_dir};
#[cfg(test)]
pub(crate) use reader::{log_files, read_records};
#[cfg(feature = "line2")]
pub(crate) use sink::write_out;
pub use sink::{
    Recording, default_dir, dir_of, emit, enabled, flush_due, init, init_with_reads, record,
    refused, run_summary_flush_task, shutdown,
};
#[cfg(test)]
pub(crate) use sink::{capture_for_test, capture_for_test_with_reads, release_test_capture};
pub(crate) use sink::{record_with_client, registry_loaded};
pub(crate) use writer::AuditLog;
pub use writer::Entry;

/// The `v` every record carries.
pub const SCHEMA_VERSION: u32 = 1;
/// The live file's name inside the audit directory.
pub const LOG_FILE: &str = "audit.jsonl";
/// The private signing key (PKCS#8 DER, owner-only).
pub const KEY_FILE: &str = "audit-key";
/// The public key, lowercase hex of the 32 raw bytes.
pub(crate) const PUBLIC_KEY_FILE: &str = "audit-key.pub";
/// The live file rotates once it would pass this size.
pub(crate) const ROTATE_BYTES: u64 = 64 * 1024 * 1024;
/// Rotated files kept: `audit.jsonl.1` (newest) .. `.4` (oldest).
pub(crate) const KEEP_ROTATED: u32 = 4;
/// `prev` of the first record ever written.
pub(crate) const GENESIS: &str = "0000000000000000000000000000000000000000000000000000000000000000";

/// What a record is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Kind {
    /// A connection was admitted.
    #[serde(rename = "connection.open")]
    ConnectionOpen,
    /// An admitted connection ended.
    #[serde(rename = "connection.close")]
    ConnectionClose,
    /// A remote peer failed admission (bad certificate or token).
    #[serde(rename = "connection.refused")]
    ConnectionRefused,
    /// A command or state-changing frame was authorized.
    #[serde(rename = "command")]
    Command,
    /// A command or frame was denied.
    #[serde(rename = "command.refused")]
    CommandRefused,
    /// One-minute folded summary of repeated local owner reads or connections.
    #[serde(rename = "command.summary")]
    CommandSummary,
    /// A command was held for approval.
    #[serde(rename = "approval.held")]
    ApprovalHeld,
    /// A held command was approved, denied, expired, or withdrawn.
    #[serde(rename = "approval.decided")]
    ApprovalDecided,
    /// A workload credential appeared in the registry.
    #[serde(rename = "credential.added")]
    CredentialAdded,
    /// A workload credential left the registry or was revoked.
    #[serde(rename = "credential.removed")]
    CredentialRemoved,
    /// A `GET_FILE` chunk was authorized.
    #[serde(rename = "file.get")]
    FileGet,
    /// A `PUT_FILE` chunk was authorized.
    #[serde(rename = "file.put")]
    FilePut,
    /// A Terminal's, tree's or surface's input lease was taken or given back.
    #[serde(rename = "input.lease")]
    InputLease,
    /// A `FORWARD_OPEN` dialed its target, or a server listener accepted a
    /// connection (refused when its connection holds every forward it may).
    #[serde(rename = "forward.open")]
    ForwardOpen,
    /// A forward ended, with its byte counts and the reason.
    #[serde(rename = "forward.close")]
    ForwardClose,
    /// A forward listener was registered: one the server listens on
    /// (`FORWARD_LISTEN`) or one a client announced (`FORWARD_ANNOUNCE`).
    #[serde(rename = "forward.listen")]
    ForwardListen,
    /// A forward listener ended: stopped by a client, or its connection
    /// ended.
    #[serde(rename = "forward.stop")]
    ForwardStop,
    /// A client offered its ssh-agent to this server's panes.
    #[serde(rename = "forward.agent.offer")]
    ForwardAgentOffer,
    /// A pane asked the offered ssh-agent to sign, with the key's
    /// fingerprint and whether it was signed.
    #[serde(rename = "forward.agent.sign")]
    ForwardAgentSign,
    /// A client answered a pane's OSC 52 clipboard read.
    #[serde(rename = "clipboard.read")]
    ClipboardRead,
    /// A pane asked to open a link on a client, or that client answered: the
    /// link's host, never the rest of it.
    #[serde(rename = "open_url")]
    OpenUrl,
}

/// High-level class of an audit record (`docs/security.md#audit-log`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RecordClass {
    /// Refusals, approvals, and credential changes.
    Security,
    /// State-changing commands, transfers, forwards, and remote activity.
    Change,
    /// Read-only queries and local owner connection open/close.
    Read,
}

/// Whether `actor` is the local owner (local transport with no workload
/// credential or delegation).
#[must_use]
pub const fn is_local_owner(actor: &AuditActor) -> bool {
    matches!(actor.transport, Transport::Local)
        && actor.credential.is_none()
        && actor.principal.is_none()
        && actor.subject.is_none()
        && actor.on_behalf_of.is_none()
}

/// Whether `action` is a read-only command action name.
#[must_use]
pub fn is_read_action(action: &str) -> bool {
    // 2.0 says after `BLOCK_READ` which method was read with.
    let action = action.split(' ').next().unwrap_or(action);
    action.starts_with("GET_")
        || matches!(
            action,
            "ARRANGEMENT_GET"
                | "MIRROR_PROVIDE"
                | "DESCRIBE_API"
                | "PRIVACY_STATUS"
                | "HOST_CHECKLIST"
                | "FORWARD_LIST"
                | "SEARCH"
                | "HOST_READ"
                | "SESSION_READ"
                | "RESOLVE"
                | "FLAVORS_READ"
                | "CREATORS_READ"
                | "RECEIPT_READ"
                | "SUBSCRIBE"
                | "VIEW_OPEN"
                | "BLOCK_READ"
                | "DATA_READ"
        )
}

/// Classify an audit record by kind, action, and actor.
#[must_use]
pub fn record_class(kind: Kind, action: &str, actor: &AuditActor) -> RecordClass {
    match kind {
        Kind::ConnectionRefused
        | Kind::CommandRefused
        | Kind::ApprovalHeld
        | Kind::ApprovalDecided
        | Kind::CredentialAdded
        | Kind::CredentialRemoved => RecordClass::Security,
        Kind::CommandSummary => RecordClass::Read,
        Kind::ConnectionOpen | Kind::ConnectionClose => {
            if is_local_owner(actor) {
                RecordClass::Read
            } else {
                RecordClass::Change
            }
        }
        Kind::Command => {
            if is_read_action(action) {
                RecordClass::Read
            } else {
                RecordClass::Change
            }
        }
        Kind::FileGet
        | Kind::FilePut
        | Kind::InputLease
        | Kind::ForwardOpen
        | Kind::ForwardClose
        | Kind::ForwardListen
        | Kind::ForwardStop
        | Kind::ForwardAgentOffer
        | Kind::ForwardAgentSign
        | Kind::ClipboardRead
        | Kind::OpenUrl => RecordClass::Change,
    }
}

/// How the decision came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Outcome {
    /// Admitted or performed.
    Allowed,
    /// Refused by policy or admission.
    Denied,
    /// Waiting for an approval.
    Held,
    /// Approved by a decider.
    Approved,
    /// Denied by a decider, expired, or withdrawn.
    Rejected,
}

/// The transport an actor came in on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Transport {
    /// The owner Unix socket (or the server itself).
    Local,
    /// QUIC (or WebTransport, from an older server).
    Quic,
    /// WebSocket.
    Wss,
    /// A same-uid `phux stdio-bridge` over ssh.
    Ssh,
}

/// Who acted. Every field but `transport` is `null` when unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditActor {
    /// The credential id (`sha256:...` for a workload key).
    pub credential: Option<String>,
    /// The credential's principal (`human`, `automation`, ...).
    pub principal: Option<String>,
    /// The person or agent the credential belongs to.
    pub subject: Option<String>,
    /// The credential that minted this one, for a delegated key.
    pub on_behalf_of: Option<String>,
    /// How the actor reached the server.
    pub transport: Transport,
}

impl Transport {
    /// The audit transport for a peer's transport.
    #[must_use]
    pub const fn of(transport: phux_protocol::policy::TransportType) -> Self {
        use phux_protocol::policy::TransportType;
        match transport {
            TransportType::UnixSocket | TransportType::Localhost => Self::Local,
            TransportType::SshTunnel => Self::Ssh,
            TransportType::Quic | TransportType::WebTransport => Self::Quic,
            TransportType::WebSocket => Self::Wss,
        }
    }
}

impl AuditActor {
    /// An unauthenticated peer on `transport` (a refused connection).
    #[must_use]
    pub const fn anonymous(transport: Transport) -> Self {
        Self {
            credential: None,
            principal: None,
            subject: None,
            on_behalf_of: None,
            transport,
        }
    }

    /// The server itself (an expiry, a registry change).
    #[must_use]
    pub const fn server() -> Self {
        Self::anonymous(Transport::Local)
    }
}

/// The actor a connection's identity names. The one place the audit actor
/// is built, so a new identity field lands here once.
#[must_use]
pub(crate) fn audit_actor(identity: &ConnectionIdentity) -> AuditActor {
    let transport = if identity.ssh_origin.is_some() {
        Transport::Ssh
    } else {
        Transport::of(identity.peer.transport)
    };
    let credential = identity.credential.as_ref();
    AuditActor {
        credential: credential.map(|credential| credential.id.clone()),
        principal: credential.map(|credential| credential.principal.clone()),
        subject: credential.and_then(|credential| credential.subject.clone()),
        // The connection's grant names its delegator, not its identity:
        // `ServerState::audit_actor` fills it.
        on_behalf_of: None,
        transport,
    }
}

/// One line of the log, in canonical field order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AuditRecord {
    /// [`SCHEMA_VERSION`].
    pub v: u32,
    /// Position in the chain, from 0, contiguous across rotation.
    pub seq: u64,
    /// RFC 3339 UTC with milliseconds.
    pub ts: String,
    /// The host that wrote it.
    pub host: String,
    /// What it is about.
    pub kind: Kind,
    /// Who acted.
    pub actor: AuditActor,
    /// The command or frame name (`KILL_RESOURCE`), or the event (`open`).
    pub action: String,
    /// What it acted on (`terminal:3`, a path, a credential id), if anything.
    pub target: Option<String>,
    /// How it came out.
    pub outcome: Outcome,
    /// Kind-specific facts; never terminal bytes, file contents, or tokens.
    pub detail: Value,
    /// The previous record's `hash`, or `GENESIS`.
    pub prev: String,
    /// Hex SHA-256 of the canonical form.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hash: String,
    /// Base64 ed25519 signature over the 32 `hash` bytes.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub sig: String,
}

impl AuditRecord {
    /// This record's class (`security`, `change`, or `read`).
    #[must_use]
    pub fn class(&self) -> RecordClass {
        record_class(self.kind, &self.action, &self.actor)
    }

    /// The bytes `hash` covers: the record without `hash` and `sig` as
    /// compact JSON, object keys sorted at every level, strings escaped as
    /// `serde_json` writes them.
    #[must_use]
    pub fn canonical(&self) -> Vec<u8> {
        let mut unsigned = self.clone();
        unsigned.hash.clear();
        unsigned.sig.clear();
        let mut out = String::new();
        if let Ok(value) = serde_json::to_value(&unsigned) {
            write_sorted(&value, &mut out);
        }
        out.into_bytes()
    }

    /// SHA-256 of [`Self::canonical`].
    #[must_use]
    pub fn digest(&self) -> [u8; 32] {
        Sha256::digest(self.canonical()).into()
    }
}

/// `value` as compact JSON with object keys sorted, whatever map order
/// `serde_json` was built with.
fn write_sorted(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (index, key) in keys.into_iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                out.push_str(&Value::from(key.as_str()).to_string());
                out.push(':');
                write_sorted(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_sorted(item, out);
            }
            out.push(']');
        }
        scalar => out.push_str(&scalar.to_string()),
    }
}

// --- names ------------------------------------------------------------------

/// The catalog name of `command`, e.g. `KILL_RESOURCE`.
#[must_use]
pub(crate) fn command_name(command: &phux_protocol::wire::frame::Command) -> &'static str {
    use phux_protocol::kinds::{self, Carrier};
    // `SESSION_KILL` shares `SESSION_DELETE`'s row, so the row cannot tell them apart.
    if matches!(
        command,
        phux_protocol::wire::frame::Command::SessionKill { .. }
    ) {
        return "SESSION_KILL";
    }
    let rule = kinds::command_rule(command);
    kinds::methods()
        .filter(|method| matches!(method.carrier, Carrier::Command(_)))
        .find(|method| method.rules.iter().any(|row| std::ptr::eq(*row, rule)))
        .map_or("COMMAND", |method| method.name)
}

/// A Terminal in the registry selector grammar: `terminal:3`, or
/// `terminal:<host>/3` on a satellite.
#[must_use]
pub(crate) fn terminal_selector(terminal: &phux_protocol::ids::ResourceId) -> String {
    use phux_protocol::ids::ResourceId;
    match terminal {
        ResourceId::Local { id } => format!("terminal:{id}"),
        ResourceId::Satellite { host, id } => format!("terminal:{}/{id}", host.as_str()),
    }
}

/// The Terminals `command` names, comma-separated, or `None`.
#[must_use]
pub(crate) fn command_target(command: &phux_protocol::wire::frame::Command) -> Option<String> {
    let named: Vec<String> = crate::policy::held_terminals(command)
        .map(terminal_selector)
        .collect();
    (!named.is_empty()).then(|| named.join(","))
}

#[cfg(test)]
mod fold_tests;
#[cfg(test)]
mod frozen_tests;
#[cfg(test)]
mod tests;
