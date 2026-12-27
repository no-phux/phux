//! `phux tag` — read and write a Terminal's L3 tags (ADR-0027).
//!
//! Tags are a JSON array of strings under [`RESOURCE_TAGS_KEY`], scoped to
//! a `ResourceId` (`docs/protocol.md#commands-events-resources`). [`apply`] is the list/add/rm
//! orchestration both `phux tag` and MCP `phux_tag` call.

use phux_protocol::ids::ResourceId;

use crate::selector::{self};

/// One tag as `phux tag` takes it: the leading `#` off, trimmed, or nothing
/// when that leaves it empty. The same rule add and rm use.
#[must_use]
pub fn one(raw: &str) -> Option<&str> {
    let text = raw.strip_prefix('#').unwrap_or(raw).trim();
    (!text.is_empty()).then_some(text)
}

/// The `phux tag --json` document, which MCP `phux_tag` also returns: each
/// matched pane's tags, read back after an edit.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct TagDocument {
    /// Document version.
    pub schema_version: crate::agent::document::V1,
    /// The action performed.
    pub action: crate::pane_requests::TagAction,
    /// One row per pane.
    pub terminals: Vec<TagRow>,
}

/// One pane's tags.
#[derive(Debug, serde::Serialize, schemars::JsonSchema)]
pub struct TagRow {
    /// The pane's canonical selector.
    pub terminal: String,
    /// Its full tag list; empty when untagged.
    pub tags: Vec<String>,
}

/// The [`TagDocument`] for `rows`, as [`apply`] returned them. One builder
/// for the CLI and the MCP `phux_tag` tool.
#[must_use]
pub fn tag_document(
    action: crate::pane_requests::TagAction,
    rows: &[(ResourceId, Vec<String>)],
) -> serde_json::Value {
    let terminals = rows
        .iter()
        .map(|(id, tags)| TagRow {
            terminal: selector::format_terminal_id(id),
            tags: tags.clone(),
        })
        .collect();
    serde_json::json!(TagDocument {
        schema_version: crate::agent::document::V1,
        action,
        terminals,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::two_pane_state;
    use phux_protocol::wire::frame::FrameKind;

}
