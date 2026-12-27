//! The documents `phux agent <verb> --json` prints and the `phux_agent_*`
//! MCP tools return. Each type's JSON Schema is that tool's published
//! output schema, so the two cannot drift.
//!
//! Nested objects publish as a bare `object`, as they always have.
//!
//! The request types are the in-process tools' arguments, and their
//! schemas the input schemas.

use std::borrow::Cow;

use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize, Serializer};

use crate::agent::detect::AgentStateReport;
use crate::agent_meta::AgentRecord;
use crate::agent_session::AgentEventRecord;
use crate::agent_wait::ObservedEdge;

/// `schema_version: 1`, which every agent document carries.
#[derive(Debug, Clone, Copy, Default)]
pub struct V1;

impl Serialize for V1 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_u8(1)
    }
}

/// A constant, not a unit struct.
impl JsonSchema for V1 {
    fn schema_name() -> Cow<'static, str> {
        "V1".into()
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(_: &mut SchemaGenerator) -> Schema {
        json_schema!({ "type": "integer", "const": 1 })
    }
}

/// A nested value published as a bare `object`.
#[must_use]
pub fn object(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "object" })
}

/// An optional nested value: `object` or `null`.
#[must_use]
pub(crate) fn object_or_null(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": ["object", "null"] })
}

/// A list of nested values: an array of bare `object`s.
#[must_use]
pub fn objects(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "array", "items": { "type": "object" } })
}

/// `agent list|show|explain`: each pane's projected agent state.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentsDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// One report per pane.
    #[schemars(schema_with = "objects")]
    pub agents: &'a [AgentStateReport],
}

/// `agent set`: the record the server confirmed.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentSetDocument<'a> {
    /// Document version.
    pub schema_version: V1,
    /// Always `set`.
    pub action: &'static str,
    /// The pane (`@N`).
    pub terminal: String,
    /// The `phux.agent/v1` record as read back.
    #[schemars(schema_with = "object")]
    pub record: &'a AgentRecord,
}

impl<'a> AgentSetDocument<'a> {
    /// The document for `record`, confirmed on `terminal`.
    #[must_use]
    pub const fn new(terminal: String, record: &'a AgentRecord) -> Self {
        Self {
            schema_version: V1,
            action: "set",
            terminal,
            record,
        }
    }
}

/// `agent clear`: the record is gone.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentClearDocument {
    /// Document version.
    pub schema_version: V1,
    /// Always `clear`.
    pub action: &'static str,
    /// The pane (`@N`).
    pub terminal: String,
    /// Always `null`.
    pub record: (),
}

impl AgentClearDocument {
    /// The document for a cleared `terminal`.
    #[must_use]
    pub const fn new(terminal: String) -> Self {
        Self {
            schema_version: V1,
            action: "clear",
            terminal,
            record: (),
        }
    }
}

/// A lifecycle transition: `{from, to, via}`.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Transition {
    /// The state held before.
    pub from: &'static str,
    /// The state entered.
    pub to: &'static str,
    /// `push` or `poll`.
    pub via: &'static str,
}

impl From<ObservedEdge> for Transition {
    fn from(edge: ObservedEdge) -> Self {
        Self {
            from: edge.from.as_str(),
            to: edge.to.as_str(),
            via: edge.via.as_str(),
        }
    }
}

/// The agent a wait observed.
#[derive(Debug, Serialize)]
pub struct WaitAgent {
    /// Declared name.
    pub name: String,
    /// Declared kind.
    pub kind: Option<String>,
    /// Declared session label.
    pub session: Option<String>,
}

impl From<&AgentRecord> for WaitAgent {
    fn from(record: &AgentRecord) -> Self {
        Self {
            name: record.name.clone(),
            kind: record.kind.clone(),
            session: record.session.clone(),
        }
    }
}

/// What a wait saw on its way.
#[derive(Debug, Serialize)]
pub struct WaitObservations {
    /// Agents still tracked (`--any` only).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub agents: Option<usize>,
    /// State changes observed.
    pub edges: u32,
    /// `METADATA_CHANGED` frames received.
    pub pushes: u32,
    /// Poll-floor reads.
    pub polls: u32,
}

/// `agent wait`: the transition that ended the wait, if one did.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentWaitDocument {
    /// Document version.
    pub schema_version: V1,
    /// The pane waited on; under `--any`, the one that matched.
    pub terminal: Option<String>,
    /// Whether a transition into a target state was observed.
    pub satisfied: bool,
    /// That transition.
    #[schemars(schema_with = "object_or_null")]
    pub edge: Option<Transition>,
    /// The level read before the wait, never evaluated.
    pub baseline: Option<&'static str>,
    /// The last state observed.
    pub state: Option<&'static str>,
    /// The agent's declared identity.
    #[schemars(schema_with = "object_or_null")]
    pub agent: Option<WaitAgent>,
    /// What the wait saw.
    #[schemars(schema_with = "object")]
    pub observations: WaitObservations,
    /// The detector's evidence for `state`.
    #[schemars(schema_with = "object_or_null")]
    pub detection: Option<AgentStateReport>,
}

/// The agent a send was checked against.
#[derive(Debug, Serialize)]
pub struct SentAgent {
    /// Declared name.
    pub name: String,
    /// Declared kind.
    pub kind: Option<String>,
}

/// `agent send-keys`: the delivered batch.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentSendKeysDocument {
    /// Document version.
    pub schema_version: V1,
    /// The pane.
    pub terminal: String,
    /// The agent the ownership check passed on.
    #[schemars(schema_with = "object")]
    pub agent: SentAgent,
    /// Keys delivered.
    pub keys: usize,
    /// Always `true`: every key was checked before any was written.
    pub verified: bool,
    /// What the receipt attests.
    pub delivery: &'static str,
    /// Input operation id, for correlation.
    pub operation_id: String,
    /// Submits it took.
    pub attempts: u32,
}

/// The agent a prompt was delivered to.
#[derive(Debug, Serialize)]
pub struct PromptAgent {
    /// Declared name.
    pub name: String,
    /// Declared kind.
    pub kind: Option<String>,
    /// Declared state before the submit.
    pub state: &'static str,
    /// Declared session label.
    pub session: Option<String>,
}

impl From<&AgentRecord> for PromptAgent {
    fn from(record: &AgentRecord) -> Self {
        Self {
            name: record.name.clone(),
            kind: record.kind.clone(),
            state: record.state.as_str(),
            session: record.session.clone(),
        }
    }
}

/// `agent prompt`: the delivered prompt and the transition after it.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentPromptDocument {
    /// Document version.
    pub schema_version: V1,
    /// The pane.
    pub terminal: String,
    /// What the receipt attests.
    pub delivery: &'static str,
    /// Input operation id, for correlation.
    pub operation_id: String,
    /// The agent the ownership check passed on.
    #[schemars(schema_with = "object")]
    pub agent: PromptAgent,
    /// Its state before the submit.
    pub pre_submit_state: &'static str,
    /// Always `null`: no freshness bound can be claimed.
    pub staleness_bound_ms: (),
    /// Submits it took.
    pub attempts: u32,
    /// Wall time of the submit.
    pub submit_ms: u64,
    /// Whether a post-delivery transition was observed.
    pub transition_observed: bool,
    /// `transition` when one was observed.
    pub matched_by: Option<&'static str>,
    /// That transition.
    #[schemars(schema_with = "object_or_null")]
    pub edge: Option<Transition>,
    /// Time spent waiting after the submit, under `--wait`.
    pub waited_ms: Option<u64>,
    /// Whether the push half ended and polling carried the wait.
    pub degraded_to_polling: bool,
}

/// The ask an answer went to.
#[derive(Debug, Serialize)]
pub struct AnsweredAsk {
    /// Ask id.
    pub id: String,
    /// The question.
    pub question: String,
    /// Published suggestions.
    pub suggestions: Vec<String>,
}

/// `agent answer`: the delivered answer.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentAnswerDocument {
    /// Document version.
    pub schema_version: V1,
    /// The pane.
    pub terminal: String,
    /// The ask answered.
    #[schemars(schema_with = "object")]
    pub ask: AnsweredAsk,
    /// The text delivered.
    pub answer: String,
    /// `choice`, `text` or `unlisted`.
    pub source: &'static str,
    /// Input operation id, for correlation.
    pub operation_id: String,
    /// Always `true`.
    pub delivered: bool,
}

/// `agent start`: the started agent and, once ready, the proof.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentStartDocument {
    /// Document version.
    pub schema_version: V1,
    /// The pane.
    pub terminal: String,
    /// The agent's name.
    pub name: String,
    /// The agent's kind.
    pub kind: String,
    /// The integration that launched it.
    pub integration: String,
    /// Always `true`: the command was typed.
    pub started: bool,
    /// Whether readiness was observed.
    pub ready: bool,
    /// The state readiness landed on; absent under `--no-wait`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "&str")]
    pub state: Option<&'static str>,
    /// `at-prompt` or `skipped`; absent under `--no-wait`.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "&str")]
    pub shell_check: Option<&'static str>,
    /// The readiness evidence; `null` under `--no-wait`.
    #[schemars(schema_with = "object_or_null")]
    pub readiness: Option<serde_json::Value>,
}

/// `agent session open`: the new `AgentSession` resource.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentSessionOpenDocument {
    /// Document version.
    pub schema_version: V1,
    /// The session (`@N`).
    pub resource: String,
    /// Its parent pane.
    pub parent: String,
    /// Agent provider slug.
    pub provider: String,
    /// The provider's own session id.
    pub native_id: Option<String>,
}

/// `agent session close`: the closed session.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentSessionCloseDocument {
    /// Document version.
    pub schema_version: V1,
    /// The session (`@N`).
    pub resource: String,
    /// Always `true`.
    pub closed: bool,
}

/// `agent emit`: the header the server stamped.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentEmitDocument {
    /// Document version.
    pub schema_version: V1,
    /// The session (`@N`).
    pub resource: String,
    /// The record's sequence number.
    pub seq: Option<u64>,
    /// The server's clock at append, ms since the Unix epoch.
    pub ts_ms: Option<u64>,
    /// The record type.
    #[serde(rename = "type")]
    pub kind: String,
}

/// `agent log`: a session's retained records.
#[derive(Debug, Serialize, JsonSchema)]
pub struct AgentLogDocument {
    /// Document version.
    pub schema_version: V1,
    /// The session (`@N`).
    pub resource: String,
    /// Its parent pane.
    pub parent: Option<String>,
    /// Agent provider slug.
    pub provider: Option<String>,
    /// The provider's own session id.
    pub native_id: Option<String>,
    /// Retained records, oldest first.
    #[schemars(schema_with = "objects")]
    pub records: Vec<AgentEventRecord>,
}

/// Lifecycle states a `phux.agent/v1` record can declare.
const DECLARED_STATES: &[&str] = &["unknown", "idle", "working", "blocked", "done"];

fn declared_states(_: &mut SchemaGenerator) -> Schema {
    json_schema!({
        "type": "array",
        "maxItems": 64,
        "items": { "type": "string", "enum": DECLARED_STATES },
    })
}

/// `phux_agent_list`: every pane, optionally filtered.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentListRequest {
    /// Include only these current states; omit or empty for all.
    #[serde(default)]
    #[schemars(schema_with = "declared_states")]
    pub states: Vec<String>,
    /// Case-insensitive words across pane address, session, agent kind/name, title and cwd.
    pub query: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_agent_show`, `phux_agent_explain` and `phux_agent_clear`: one pane.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentTargetRequest {
    /// Target selector resolving to one pane (`@N`, `host/@N`, `session:group.pane`, `#tag`, or
    /// `.`). `.` or none: the pane this runs in, else the focused pane.
    pub target: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_agent_set`: the whole `phux.agent/v1` record to declare.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgentSetRequest {
    /// Target selector resolving to one pane (`@N`, `host/@N`, `session:group.pane`, `#tag`, or
    /// `.`). `.` or none: the pane this runs in, else the focused pane.
    pub target: Option<String>,
    /// Human-facing agent name; must not be blank.
    pub name: String,
    /// Open-vocabulary kind slug, e.g. `claude` or `codex`. Omitted, the pane keeps its current
    /// kind.
    pub kind: Option<String>,
    /// Declared lifecycle state.
    #[schemars(extend("enum" = DECLARED_STATES))]
    pub state: Option<String>,
    /// Declared attention priority (defaults derive from state).
    #[schemars(extend("enum" = ["none", "low", "normal", "high"]))]
    pub attention: Option<String>,
    /// Free-form association label (fleet/job name).
    pub session: Option<String>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}
