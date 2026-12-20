//! The documents `phux_signal`, `phux_tag` and `phux_rename` return. Each
//! type's JSON Schema is that tool's published output schema. The CLI verbs
//! print differently shaped `--json` documents, so these stay here.

use phux_client::agent::document::V1;
use phux_client::pane_requests::TagAction;
use schemars::JsonSchema;
use serde::Serialize;

/// `phux_signal`: a delivered signal.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct SignalDocument {
    /// Document version.
    pub schema_version: V1,
    /// Always `true`: a refusal is a tool error.
    pub signaled: bool,
    /// The target as given.
    pub target: String,
    /// The signal as given.
    pub signal: String,
}

/// `phux_tag`: each matched pane's tags, read back after an edit.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct TagDocument {
    /// Document version.
    pub schema_version: V1,
    /// The action performed.
    pub action: TagAction,
    /// One row per pane.
    pub terminals: Vec<TagRow>,
}

/// One pane's tags.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct TagRow {
    /// The pane's canonical selector.
    pub terminal: String,
    /// Its full tag list; empty when untagged.
    pub tags: Vec<String>,
}

/// `phux_rename`: a renamed session.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct RenameDocument {
    /// Document version.
    pub schema_version: V1,
    /// The rename.
    pub renamed: Renamed,
}

/// A session's old and new name.
#[derive(Debug, Serialize, JsonSchema)]
pub(crate) struct Renamed {
    /// The old name.
    pub from: String,
    /// The new name.
    pub to: String,
}
