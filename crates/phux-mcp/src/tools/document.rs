//! The documents and the requests of the core pane tools. Each document's JSON
//! Schema is that tool's published output schema, and each request's its
//! `inputSchema` (field docs are the property descriptions). The CLI verbs print
//! differently shaped `--json` documents, so these stay here.

use phux_client::agent::document::objects;
use schemars::JsonSchema;
use serde::Serialize;
use serde_json::Value;

/// `phux_snapshot`: one screen read.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "only its schema is read")]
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
#[derive(JsonSchema)]
#[serde(rename_all = "lowercase")]
#[expect(dead_code, reason = "only its schema is read")]
pub(crate) enum SnapshotFormat {
    /// Inline-styled markup.
    Html,
    /// Re-playable VT escape sequences.
    Vt,
}

/// `phux_send_keys`: input for one pane.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "only its schema is read")]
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
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "only its schema is read")]
pub(crate) struct WaitRequest {
    /// Target selector. Omit for the focused session.
    pub target: Option<String>,
    /// Succeed once any visible line contains this substring.
    pub until: Option<String>,
    /// Succeed once any single line matches this Rust regular expression. Cannot be combined with
    /// `until`; an invalid pattern is refused.
    pub regex: Option<String>,
    /// Succeed once the screen holds still this long. Default when neither `until` nor `regex` is
    /// given.
    pub idle_ms: Option<u64>,
    /// Match only within the last N lines with content, reading that much history. 0 = all
    /// retained history, capped at 10000. Omit for the viewport only.
    pub tail: Option<u32>,
    /// Ignore lines the shell marked as typed input (OSC-133), so a command's own echo cannot
    /// match. Without shell marks nothing is filtered. Default false.
    #[serde(default)]
    pub output_only: bool,
    /// Give up after this many seconds. Default: wait forever.
    pub timeout_secs: Option<u64>,
    /// Override the UDS path. Defaults to `PHUX_SOCKET` or the daemon default.
    pub socket: Option<String>,
}

/// `phux_watch`: one bounded batch.
#[derive(JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(dead_code, reason = "only its schema is read")]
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
    use phux_client::send_keys::{PastedDocument, SentDocument};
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
        let panes = [ResourceId::local(7)];
        let sent = json!(SentDocument::new(&panes, 1));
        validate_output("phux_send_keys", &result_document(sent));
        let pasted = json!(PastedDocument {
            sent: SentDocument::new(&panes, 1),
            untrusted: false
        });
        validate_output("phux_paste", &result_document(pasted));
        let waited = phux_client::wait::WaitResult {
            outcome: phux_client::wait::WaitOutcome::TimedOut,
            screen: phux_client::snapshot::ScreenState::default(),
            polls: 3,
        };
        let waited = json!(phux_client::wait::WaitDocument::from(&waited));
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
