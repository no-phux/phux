//! The documents `phux send-keys|paste --json` print and the
//! `phux_send_keys` and `phux_paste` MCP tools return. Their JSON Schemas are
//! those tools' published output schemas.

use phux_protocol::ResourceId;
use schemars::JsonSchema;
use serde::Serialize;

use crate::agent::document::V1;

/// Input the panes accepted.
#[derive(Debug, Serialize, JsonSchema)]
pub struct SentDocument {
    /// Document version.
    pub schema_version: V1,
    /// Always `true`: a refusal is an error.
    pub sent: bool,
    /// The first pane's canonical selector.
    pub pane: String,
    /// The first pane's id; null for a satellite.
    pub terminal_id: Option<u32>,
    /// Every pane reached (several for a `#tag`); null for a satellite.
    pub terminal_ids: Vec<Option<u32>>,
    /// How many input events each pane received.
    pub events: usize,
}

impl SentDocument {
    /// `events` sent to each of `panes`, in order.
    #[must_use]
    pub fn new(panes: &[ResourceId], events: usize) -> Self {
        Self {
            schema_version: V1,
            sent: true,
            pane: panes
                .first()
                .map_or_default(crate::selector::format_terminal_id),
            terminal_id: panes.first().and_then(ResourceId::local_id),
            terminal_ids: panes.iter().map(ResourceId::local_id).collect(),
            events,
        }
    }
}

/// A paste the panes accepted.
#[derive(Debug, Serialize, JsonSchema)]
pub struct PastedDocument {
    /// What was sent.
    #[serde(flatten)]
    pub sent: SentDocument,
    /// Whether the payload was marked untrusted.
    pub untrusted: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `phux send-keys|paste --json` and `phux_send_keys`/`phux_paste` print
    /// these documents: the CLI's ids and `events` beside the tool's `pane`.
    #[test]
    fn sent_documents_carry_both_surfaces_fields() {
        let panes = [ResourceId::local(7), ResourceId::satellite("edge", 3)];
        let pasted = PastedDocument {
            sent: SentDocument::new(&panes, 1),
            untrusted: true,
        };
        assert_eq!(
            serde_json::json!(pasted),
            serde_json::json!({
                "schema_version": 1,
                "sent": true,
                "pane": "@7",
                "terminal_id": 7,
                "terminal_ids": [7, null],
                "events": 1,
                "untrusted": true,
            })
        );
    }
}
