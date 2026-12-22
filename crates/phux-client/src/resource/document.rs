//! The documents `phux resource show|wait|methods --json` print and the
//! `phux_resource_*` MCP tools return. Each type's JSON Schema is that
//! tool's published output schema, so the two cannot drift.
//!
//! The request types are those tools' arguments, and their schemas the
//! input schemas.

use phux_core::process::TerminalProcessState;
use phux_protocol::ids::{ClientId, ResourceKind};
use phux_protocol::wire::frame::PaneNotify;
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::methods::{MethodAvailability, ResourceMethods, Unavailable, verb_label};
use super::show::ResourceDetails;
use super::wait::{ExitReport, ResourceWait};
use crate::agent::document::{V1, object_or_null};
use crate::agent_meta::AgentRecord;
use crate::selector::format_terminal_id;

impl ResourceDetails {
    /// The `resource show --json` document, typed.
    #[must_use]
    pub fn document(&self) -> ResourceShowDocument<'_> {
        let info = &self.info;
        ResourceShowDocument {
            schema_version: V1,
            resource: format_terminal_id(&info.id),
            kind: super::kind_name(info.kind),
            parent: info.parent.as_ref().map(format_terminal_id),
            session: self.session.as_deref(),
            title: info.title.as_deref(),
            cwd: info.cwd.as_deref(),
            lifecycle: super::lifecycle_name(info.lifecycle),
            exit: info.exit.as_ref().map(super::exit_facet_json),
            producer: super::producer_name(info),
            control: info
                .control
                .map(phux_protocol::wire::frame::ControlClass::name),
            input_holder: info.input_holder.map(ClientId::get),
            viewers: info.viewers.iter().copied().map(ClientId::get).collect(),
            process: self.process.as_ref(),
            tags: self.tags.as_deref(),
            notify: self.notify.map(PaneNotify::as_str),
            agent: self.agent.as_ref(),
            program_status: self.program_status.as_ref(),
            controller: self.controller.as_ref(),
            sized_by: self.sized_by.as_ref(),
            ports: self.ports.as_deref(),
            notes: self.notes.as_deref(),
            agent_session: info.agent.as_ref().map(|facet| {
                json!({
                    "provider": facet.provider,
                    "native_id": facet.native_id,
                    "state": facet.state,
                })
            }),
            unreachable: &self.unreachable,
        }
    }
}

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

impl ResourceWait {
    /// The `resource wait --json` document, typed.
    #[must_use]
    pub fn document(&self) -> ResourceWaitDocument<'_> {
        ResourceWaitDocument {
            schema_version: V1,
            resource: format_terminal_id(&self.resource),
            outcome: self.outcome.as_str(),
            exit: self.exit.as_ref(),
            retained: self.retained,
            waited_ms: u64::try_from(self.waited.as_millis()).unwrap_or(u64::MAX),
            cursor: self.cursor.as_ref().map(ToString::to_string),
            evidence_lost: self.evidence_lost,
        }
    }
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

impl MethodAvailability {
    /// One `methods[]` entry, typed.
    #[must_use]
    pub fn entry(self) -> MethodEntry {
        MethodEntry {
            name: self.method.name,
            facet: self.facet.map_or("substrate", ResourceKind::as_str),
            verb: verb_label(self.method.verbs()),
            mutating: self.method.mutating(),
            dangerous: self.method.dangerous,
            available: self.available(),
            reason: self.unavailable.map(Unavailable::as_str),
        }
    }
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

impl ResourceMethods {
    /// The `resource methods --json` document, typed.
    #[must_use]
    pub fn document(&self) -> ResourceMethodsDocument {
        ResourceMethodsDocument {
            schema_version: V1,
            resource: format_terminal_id(&self.resource),
            kind: super::kind_name(self.kind),
            methods: self
                .methods
                .iter()
                .copied()
                .map(MethodAvailability::entry)
                .collect(),
        }
    }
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
    use crate::resource::wait::WaitOutcome;

    /// `--json` keeps the keys, and their order, of the `json!` literal the
    /// typed document replaced.
    #[test]
    fn the_show_document_keeps_its_keys_in_order() {
        let details = ResourceDetails {
            info: ResourceInfo::new(ResourceId::local(7), WindowId::new(2), 80, 24),
            session: Some("work".to_owned()),
            process: None,
            tags: Some(vec!["build".to_owned()]),
            notify: None,
            agent: None,
            program_status: None,
            controller: None,
            sized_by: None,
            ports: None,
            notes: None,
            unreachable: Vec::new(),
        };
        assert_eq!(
            serde_json::to_string(&details.document()).ok().as_deref(),
            Some(concat!(
                r#"{"schema_version":1,"resource":"@7","kind":"terminal","parent":null,"#,
                r#""session":"work","title":null,"cwd":null,"lifecycle":"running","exit":null,"#,
                r#""producer":null,"control":null,"input_holder":null,"viewers":[],"#,
                r#""process":null,"tags":["build"],"notify":null,"agent":null,"#,
                r#""program_status":null,"controller":null,"sized_by":null,"ports":null,"#,
                r#""notes":null,"agent_session":null,"unreachable":[]}"#,
            ))
        );
    }

    /// `--json` keeps the keys, and their order, of the `json!` literal the
    /// typed document replaced.
    #[test]
    fn the_wait_document_keeps_its_keys_in_order() {
        let wait = ResourceWait {
            resource: ResourceId::local(7),
            outcome: WaitOutcome::Exited,
            exit: Some(ExitReport {
                status: Some(42),
                signal: None,
                reason: Some("exited"),
                exited_at_ms: Some(10),
            }),
            retained: true,
            waited: Duration::from_millis(5),
            cursor: None,
            cursor_void: false,
            evidence_lost: false,
        };
        assert_eq!(
            serde_json::to_string(&wait.document()).ok().as_deref(),
            Some(concat!(
                r#"{"schema_version":1,"resource":"@7","outcome":"exited","#,
                r#""exit":{"status":42,"signal":null,"reason":"exited","exited_at_ms":10},"#,
                r#""retained":true,"waited_ms":5,"cursor":null,"evidence_lost":false}"#,
            ))
        );
    }

    /// `--json` keeps the keys, and their order, of the `json!` literal the
    /// typed document replaced.
    #[test]
    fn the_methods_document_keeps_its_keys_in_order() {
        let report = ResourceMethods {
            resource: ResourceId::local(7),
            kind: ResourceKind::Terminal,
            methods: vec![MethodAvailability {
                method: &SUBSTRATE_METHODS[0],
                facet: None,
                unavailable: Some(Unavailable::WrongKind),
            }],
        };
        let method = &SUBSTRATE_METHODS[0];
        let (name, verb) = (method.name, verb_label(method.verbs()));
        let (mutating, dangerous) = (method.mutating(), method.dangerous);
        assert_eq!(
            serde_json::to_string(&report.document()).ok(),
            Some(format!(
                concat!(
                    r#"{{"schema_version":1,"resource":"@7","kind":"terminal","methods":["#,
                    r#"{{"name":"{}","facet":"substrate","verb":"{}","mutating":{},"#,
                    r#""dangerous":{},"available":false,"reason":"wrong_kind"}}]}}"#,
                ),
                name, verb, mutating, dangerous,
            ))
        );
    }
}
