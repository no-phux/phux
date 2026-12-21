//! The documents the core pane tools build here, and the requests of the
//! tools among them that run in-process. Each document's JSON Schema is that
//! tool's published output schema, and each request's its `inputSchema`
//! (field docs are the property descriptions). The CLI verbs print
//! differently shaped `--json` documents, so these stay here.

use phux_client::agent::document::{V1, objects};
use schemars::{JsonSchema, Schema, SchemaGenerator, json_schema};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// `phux_snapshot`: one screen read.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SnapshotRequest {
    /// Target selector. Omit for the focused session.
    pub target: Option<String>,
    /// Include scrollback history. 0 = all retained history; N = the most-recent N rows. Omit for
    /// the viewport only.
    pub scrollback: Option<u32>,
    /// When true, include per-cell OSC-133 marks and styles. Default false.
    #[serde(default)]
    pub cells: bool,
    /// Render through the server's libghostty-vt Formatter instead of the lines/cells projection:
    /// 'html' for inline-styled markup, 'vt' for re-playable VT escape sequences (base64 in the
    /// `rendered.data` field). Populates the reply's `rendered` field. Cannot be combined with
    /// `cells`.
    pub format: Option<SnapshotFormat>,
    /// Return only the last N rendered rows (history, then viewport). 0 = all, capped at 10000.
    /// The viewport is a floor — a grid is never returned in part — so a client narrower than the
    /// viewport returns more rows than asked, never fewer, and `truncated` reports what was
    /// dropped. With `format`, this instead bounds how far back the rendered capture reaches (same
    /// request as `scrollback`).
    pub tail: Option<u32>,
    /// Join soft-wrapped rows into logical lines (rows as written, not as painted), so a match
    /// straddling a wrap is findable. Cannot be combined with `cells`: cell coordinates are grid
    /// coordinates and do not survive the join. With `format`, this instead asks the server's
    /// Formatter to join soft-wrapped rows in the rendered capture.
    #[serde(default)]
    pub unwrap: bool,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_snapshot`'s rendered capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SnapshotFormat {
    /// Inline-styled markup.
    Html,
    /// Re-playable VT escape sequences.
    Vt,
}

/// `phux_send_keys`: input for one pane.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct SendKeysRequest {
    /// Target selector.
    pub target: String,
    /// Key specs: named keys (`Enter`, `C-c`, `M-x`, `Up`) or literal text. A literal run
    /// immediately before `Enter` is sent as one submission-safe paste.
    // Wider than the adapter's 64 items of 4096 bytes: a long literal
    // prompt is one key.
    #[schemars(length(min = 1, max = 4096), inner(length(min = 1, max = 1_048_576)))]
    pub keys: Vec<String>,
    /// Hold the input until nobody has typed into the pane for this many seconds and no typed line
    /// is pending, then send it whole. Use it when a person may be typing in the pane.
    #[schemars(extend("exclusiveMinimum" = 0, "maximum" = crate::tools::MAX_TIMEOUT_SECS))]
    pub when_quiet: Option<f64>,
    /// With `when_quiet`, give up after this many seconds and send nothing: a `timed_out` error.
    /// Default 60.
    #[schemars(extend("exclusiveMinimum" = 0, "maximum" = crate::tools::MAX_TIMEOUT_SECS))]
    pub timeout: Option<f64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_wait`: one poll of a pane.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct WaitRequest {
    /// Target selector. Omit for the focused session.
    pub target: Option<String>,
    /// Succeed once any visible line contains this substring.
    pub until: Option<String>,
    /// Succeed once the screen holds still this long. Default when `until` is absent.
    pub idle_ms: Option<u64>,
    /// Give up after this many seconds. Default: wait forever.
    pub timeout_secs: Option<u64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_watch`: one bounded batch.
#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct WatchRequest {
    /// Pane selector to watch. Omit to watch server-wide events and every local pane's
    /// `agent_state` changes.
    pub target: Option<String>,
    /// Return after collecting this many items, `agent_state` included. Omit for no count cap.
    pub max_events: Option<usize>,
    /// Return after this many seconds regardless of count. Strongly recommended — without it the
    /// call blocks until the server exits.
    pub timeout_secs: Option<u64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_send_keys`: input the pane accepted.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct SentDocument {
    /// Always `true`: a refusal is a tool error.
    pub sent: bool,
    /// The pane's canonical selector.
    pub pane: String,
}

/// `phux_paste`: a paste the pane accepted.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct PastedDocument {
    /// Always `true`: a refusal is a tool error.
    pub sent: bool,
    /// The pane's canonical selector.
    pub pane: String,
    /// Whether the payload was marked untrusted.
    pub untrusted: bool,
}

/// `phux_wait`: how the poll ended.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct WaitDocument {
    /// `met` or `timed_out`.
    #[schemars(schema_with = "wait_outcome")]
    pub outcome: &'static str,
    /// How many screen reads it took.
    pub polls: u32,
}

fn wait_outcome(_: &mut SchemaGenerator) -> Schema {
    json_schema!({ "type": "string", "enum": ["met", "timed_out"] })
}

/// `phux_kill` (and `phux_app_close`): a close the server accepted.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct KillDocument {
    /// Document version.
    pub schema_version: V1,
    /// Always `true`: the frozen 1.x close-ack field, not exit evidence.
    pub killed: bool,
    /// The target as given.
    pub target: String,
    /// Always `true`: the server accepted the close.
    pub accepted: bool,
    /// Always `false`: the reply does not wait for the processes to end.
    pub end_observed: bool,
    /// How many members a session kill ended, when the server said.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[schemars(with = "u32")]
    pub members: Option<u32>,
}

/// `phux_watch`: a bounded batch of watch items, in push order.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct WatchDocument {
    /// `2`: `events[].event` gained `agent_state`. `3`: it gained
    /// `ports_changed` (with `controller_changed` before it).
    #[schemars(extend("const" = 3))]
    pub schema_version: u8,
    /// The items, each a `phux watch --json` line.
    #[schemars(schema_with = "objects")]
    pub events: Vec<Value>,
    /// `events.len()`.
    pub count: usize,
}

#[cfg(test)]
mod tests {
    use phux_client::agent::document::V1;
    use phux_client::launch::{LaunchListDocument, LaunchableDocument, LaunchedDocument};
    use phux_client::run::{RunDocument, RunResult};
    use phux_client::upload::{UploadDocument, UploadOutcome, UploadReceipt};
    use phux_protocol::ids::ResourceId;
    use serde_json::json;

    use super::*;
    use crate::contract_tests::validate_output;
    use crate::contracts::result_document;

    /// The documents the core tools return, as `tools/call` carries them,
    /// match their published schemas.
    #[test]
    fn the_core_documents_match_their_published_schemas() {
        let pane = || "@7".to_owned();
        let sent = json!(SentDocument {
            sent: true,
            pane: pane()
        });
        validate_output("phux_send_keys", &result_document(sent));
        let pasted = json!(PastedDocument {
            sent: true,
            pane: pane(),
            untrusted: false
        });
        validate_output("phux_paste", &result_document(pasted));
        let waited = json!(WaitDocument {
            outcome: "timed_out",
            polls: 3
        });
        validate_output("phux_wait", &result_document(waited));
        let event = json!({ "event": "bell", "terminal": "@7" });
        let watched = json!(WatchDocument {
            schema_version: 3,
            events: vec![event],
            count: 1
        });
        validate_output("phux_watch", &result_document(watched));
        let receipt = UploadReceipt {
            terminal_id: ResourceId::satellite("box", 7),
            transfer_id: 1,
            outcome: UploadOutcome::Completed,
            path: Some("/tmp/a.png".to_owned()),
            code: None,
            message: String::new(),
        };
        let uploaded = json!(UploadDocument {
            schema_version: V1,
            receipt: &receipt
        });
        validate_output("phux_upload", &result_document(uploaded));
        let result = RunResult {
            command: "false".to_owned(),
            exit_code: 1,
            output: String::new(),
            duration_ms: 5,
            truncated: false,
        };
        let ran = json!(RunDocument {
            result: &result,
            schema_version: V1
        });
        validate_output("phux_run", &result_document(ran));
        let created = json!(phux_client::session::NewSessionDocument {
            schema_version: V1,
            session: "work",
            terminal_id: 7,
        });
        validate_output("phux_new", &result_document(created));
        let argv = ["claude".to_owned()];
        let launched = json!(LaunchedDocument {
            schema_version: V1,
            terminal_id: 7,
            integration: "claude",
            plugin: "anthropic",
            argv: &argv,
        });
        validate_output("phux_launch", &result_document(launched));
        let listed = json!(LaunchListDocument {
            schema_version: V1,
            integrations: vec![LaunchableDocument {
                integration: "claude".to_owned(),
                plugin: "anthropic".to_owned(),
                display_name: None,
                kind: Some("terminal-agent".to_owned()),
                agent_kind: None,
                native: false,
                native_available: false,
                native_detail: None,
            }],
        });
        validate_output("phux_launch", &result_document(listed));
    }
}
