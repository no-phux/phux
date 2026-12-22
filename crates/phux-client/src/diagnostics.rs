//! The documents `phux status --json` and `phux doctor --json` print, which
//! the `phux_status` and `phux_doctor` MCP tools return unchanged. Each
//! type's JSON Schema is that tool's published output schema.

use phux_protocol::wire::RemoteListenerSlot;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::Serialize;
use serde_json::Value;

use crate::agent::document::{V1, object, object_or_null, objects};

/// `phux status --json` and `phux_status`: the server behind one socket, or
/// why none answered.
#[derive(Debug, Serialize, JsonSchema)]
#[serde(untagged)]
#[schemars(extend("type" = "object"))]
pub enum StatusDocument<'a> {
    /// A server answered.
    Running(Box<RunningStatus<'a>>),
    /// Nothing listens on the socket.
    Stopped(StoppedStatus),
}

/// A running server. `unreachable` is always present, empty when the fleet
/// view is complete.
#[derive(Debug, Serialize, JsonSchema)]
pub struct RunningStatus<'a> {
    /// Document version.
    pub schema_version: V1,
    /// Always true.
    #[schemars(schema_with = "always_true")]
    pub running: bool,
    /// The server pid from the socket's peer credentials; null when the
    /// platform exposes none, never a sign that no server runs.
    pub pid: Option<i32>,
    /// The socket described.
    pub socket: String,
    /// When the server bound the socket, seconds since the epoch.
    pub since_unix_secs: Option<i64>,
    /// The protocol version the server answered with.
    pub protocol: ProtocolVersion,
    /// This client's protocol version.
    pub client_protocol: ProtocolVersion,
    /// The running server's release, when recorded.
    pub server_version: Option<&'a str>,
    /// This client's release.
    pub client_version: &'a str,
    /// The additive server features advertised, by name.
    pub features: &'a [&'static str],
    /// Attached clients across every session.
    pub clients: u32,
    /// Hub-local sessions, name-sorted.
    pub sessions: Vec<StatusSession<'a>>,
    /// Ids of panes on federated satellites.
    pub satellite_terminals: &'a [String],
    /// Per-satellite degradation notices.
    pub unreachable: &'a [String],
    /// The server's keep-awake record.
    #[schemars(schema_with = "object_or_null")]
    pub keep_awake: Option<&'a Value>,
    /// This machine's policy.
    #[schemars(schema_with = "object_or_null")]
    pub machine_policy: Option<Value>,
    /// Whether the server is a federation hub.
    pub hub: Option<bool>,
    /// Whether this socket's service unit starts its server with `--hub`.
    pub unit_hub: Option<bool>,
    /// Why the pane this process's environment names is not where it runs.
    /// Absent when it is, and outside every pane.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pane_problem: Option<String>,
    /// The server's remote listeners and relay tunnels.
    #[schemars(schema_with = "objects")]
    pub remote_listeners: &'a [RemoteListenerSlot],
    /// The log paths to read next.
    pub logs: StatusLogs,
}

/// A protocol version triple.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ProtocolVersion {
    /// Major version.
    pub major: u16,
    /// Minor version.
    pub minor: u16,
    /// Patch version.
    pub patch: u16,
}

impl From<(u16, u16, u16)> for ProtocolVersion {
    fn from((major, minor, patch): (u16, u16, u16)) -> Self {
        Self {
            major,
            minor,
            patch,
        }
    }
}

/// One session of a status document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct StatusSession<'a> {
    /// The session name.
    pub name: &'a str,
    /// Its window count.
    pub windows: u16,
    /// Clients attached to it.
    pub attached_clients: u16,
}

/// Where the server and its clients log.
#[derive(Debug, Serialize, JsonSchema)]
pub struct StatusLogs {
    /// The server log.
    pub server: String,
    /// The directory of the per-pid client logs.
    pub client_dir: String,
}

/// No server listens: the error-contract `error` and `remedy`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct StoppedStatus {
    /// Document version.
    pub schema_version: V1,
    /// Always false.
    #[schemars(schema_with = "always_false")]
    pub running: bool,
    /// The socket described.
    pub socket: String,
    /// Why nothing answered.
    pub error: StatusError,
    /// The way out.
    pub remedy: String,
}

/// The `error` of a stopped status document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct StatusError {
    /// The stable error code.
    pub code: &'static str,
    /// What went wrong, for a person.
    pub message: String,
}

fn always_true(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "boolean", "const": true })
}

fn always_false(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "boolean", "const": false })
}

/// `phux doctor --json` and `phux_doctor`: every health check's verdict.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DoctorDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// Whether no check failed.
    pub ok: bool,
    /// How many checks failed.
    pub failed: usize,
    /// One row per check; names repeat.
    pub checks: Vec<DoctorCheck<'a>>,
    /// What works on this host.
    #[schemars(schema_with = "object")]
    pub checklist: Value,
}

/// One health check's verdict.
#[derive(Debug, Serialize, JsonSchema)]
pub struct DoctorCheck<'a> {
    /// The check's stable name.
    pub name: &'static str,
    /// `pass`, `warn` or `fail`.
    #[schemars(schema_with = "check_status")]
    pub status: &'static str,
    /// What was found, and where.
    pub detail: &'a str,
    /// What to do about it, when there is something to do.
    pub hint: Option<&'a str>,
}

fn check_status(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["pass", "warn", "fail"] })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `phux doctor --json` keeps the keys, and their order, of the `json!`
    /// literal the typed document replaced.
    #[test]
    fn the_doctor_document_keeps_its_keys_in_order() {
        let doc = DoctorDocument {
            schema_version: V1,
            ok: false,
            failed: 1,
            checks: vec![DoctorCheck {
                name: "server-health",
                status: "fail",
                detail: "crash-loop",
                hint: None,
            }],
            checklist: serde_json::json!({}),
        };
        assert_eq!(
            serde_json::to_string(&doc).ok().as_deref(),
            Some(concat!(
                r#"{"schema_version":1,"ok":false,"failed":1,"checks":[{"name":"server-health","#,
                r#""status":"fail","detail":"crash-loop","hint":null}],"#,
                r#""checklist":{}}"#,
            ))
        );
    }
}
