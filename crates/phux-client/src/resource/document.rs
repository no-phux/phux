//! The documents `phux resource show|wait|methods --json` print and the
//! `phux_resource_*` MCP tools return. Each type's JSON Schema is that
//! tool's published output schema, so the two cannot drift.
//!
//! The request types are those tools' arguments, and their schemas the
//! input schemas.

use phux_core::process::TerminalProcessState;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::wait::ExitReport;
use crate::agent::document::{V1, object_or_null};
use crate::agent_meta::AgentRecord;

/// `phux resource show --json` and `phux_resource_show` on a live engine.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ResourceShowDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The resource id.
    pub resource: String,
    /// Its kind.
    pub kind: &'static str,
    /// The parent resource's id.
    pub parent: Option<String>,
    /// The session whose window holds it, for a Terminal.
    pub session: Option<&'a str>,
    /// Its title.
    pub title: Option<&'a str>,
    /// Its working directory.
    pub cwd: Option<&'a str>,
    /// `running`, `frozen` or `exited`.
    pub lifecycle: &'static str,
    /// How a retained process exited.
    #[schemars(schema_with = "object_or_null")]
    pub exit: Option<Value>,
    /// A document's producer: `connected` or `gone`.
    pub producer: Option<&'static str>,
    /// A document's control class.
    pub control: Option<&'static str>,
    /// The connection holding the input lease.
    pub input_holder: Option<u32>,
    /// Connections watching without input (ADR-0127), ascending.
    pub viewers: Vec<u32>,
    /// The Terminal's process facts.
    #[schemars(schema_with = "object_or_null")]
    pub process: Option<&'a TerminalProcessState>,
    /// Its `phux.tags/v1` tags; null when the read was refused.
    pub tags: Option<&'a [String]>,
    /// The Terminal's `phux.notify/v1` mode.
    pub notify: Option<&'static str>,
    /// The Terminal's declared `phux.agent/v1` record.
    #[schemars(schema_with = "object_or_null")]
    pub agent: Option<&'a AgentRecord>,
    /// OSC 7501 active record and record-id index.
    pub program_status: Option<&'a Value>,
    /// The connection that last typed into the Terminal.
    pub controller: Option<&'a Value>,
    /// The connection whose view last sized the Terminal.
    pub sized_by: Option<&'a Value>,
    /// The TCP ports the Terminal's process tree listens on.
    #[schemars(schema_with = "ports")]
    pub ports: Option<&'a [crate::ports::ListeningPort]>,
    /// The Terminal's last notes, oldest first; a note with an `id` replaced
    /// the earlier one with that id.
    #[schemars(schema_with = "notes")]
    pub notes: Option<&'a [phux_protocol::note::Note]>,
    /// The `AgentSession` facet.
    #[schemars(schema_with = "object_or_null")]
    pub agent_session: Option<Value>,
    /// Degradation notices; empty means the view is complete.
    pub unreachable: &'a [String],
}

fn ports(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": ["array", "null"],
        "items": {
            "type": "object",
            "properties": {
                "port": { "type": "integer" },
                "address": { "type": "string" },
                "family": { "type": "string", "enum": ["ipv4", "ipv6"] },
                "pid": { "type": "integer" }
            },
            "required": ["port", "address", "family", "pid"]
        }
    })
}

fn notes(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": ["array", "null"],
        "items": {
            "type": "object",
            "properties": {
                "level": { "type": "string", "enum": ["info", "warn", "error"] },
                "title": { "type": "string" },
                "body": { "type": "string" },
                "at": { "type": "integer" },
                "notify": { "type": "boolean" },
                "id": { "type": "string" }
            },
            "required": ["level", "title", "at"]
        }
    })
}

/// `phux resource wait --json` and `phux_resource_wait`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ResourceWaitDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// The resource waited on.
    pub resource: String,
    /// `exited`, `gone` or `timed_out`.
    #[schemars(schema_with = "wait_outcome")]
    pub outcome: &'static str,
    /// How the process ended, when it did.
    pub exit: Option<&'a ExitReport>,
    /// Whether the resource is still retained after its exit.
    pub retained: bool,
    /// Wall time from the start of the deadline.
    pub waited_ms: u64,
    /// Where to resume: pass it back as the next wait's `after`.
    pub cursor: Option<String>,
    /// A close may have been missed: a `gone` may hide an exit.
    pub evidence_lost: bool,
}

fn wait_outcome(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["exited", "gone", "timed_out"] })
}

/// One method of a `resource methods --json` document.
#[derive(Debug, Serialize, JsonSchema)]
pub struct MethodEntry {
    /// The method's catalog name.
    pub name: &'static str,
    /// The kind whose facet defines it, or `substrate`.
    pub facet: &'static str,
    /// The verbs it needs, `BIND+OBSERVE` in bit order, or `none`.
    pub verb: String,
    /// Whether it changes state.
    pub mutating: bool,
    /// Whether it is dangerous.
    pub dangerous: bool,
    /// Whether it is available here.
    pub available: bool,
    /// Why it is unavailable; null when it is available.
    #[schemars(schema_with = "unavailable_reason")]
    pub reason: Option<&'static str>,
}

fn unavailable_reason(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": ["string", "null"],
        "enum": ["feature_unadvertised", "wrong_kind", "transport", "unimplemented", null]
    })
}

/// `phux resource methods --json` and `phux_resource_methods`.
#[derive(Debug, Serialize, JsonSchema)]
pub struct ResourceMethodsDocument {
    /// Document version.
    pub schema_version: V1,
    /// The resource.
    pub resource: String,
    /// Its kind.
    pub kind: &'static str,
    /// Every substrate and facet method, judged.
    pub methods: Vec<MethodEntry>,
}

/// `phux_resource_show` and `phux_resource_methods`: one resource.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceRequest {
    /// Resource selector. A direct id (`@N`, `host/@N`) is used as given, so a resource that
    /// already exited can still be named.
    pub target: String,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_resource_wait`: a bounded wait on one resource's exit.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ResourceWaitRequest {
    /// Resource selector, as `phux_resource_show` takes.
    pub target: String,
    /// Give up after this many seconds, 1..=3600.
    #[schemars(range(min = 1, max = 3600))]
    pub timeout_secs: u64,
    /// The `cursor` a previous `phux_resource_wait` (or `phux watch`) returned.
    #[schemars(length(min = 3, max = 4096))]
    pub after: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use phux_protocol::ids::{ResourceId, WindowId};
    use phux_protocol::kinds::SUBSTRATE_METHODS;
    use phux_protocol::wire::info::ResourceInfo;

    use super::*;

}
