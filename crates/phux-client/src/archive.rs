//! The documents `phux archive export` writes and `phux archive import`
//! prints, which the `phux_archive` MCP tool returns.
//!
//! Their JSON Schemas are that tool's published output schema; the capture
//! and import logic stays in the `phux` binary.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// A session archive: `archive export` writes it, `archive import` and
/// `project open` read it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceArchive {
    /// Archive schema: 1, 2 or 3 on read, 3 on write.
    pub schema_version: u8,
    /// The archived sessions.
    pub sessions: Vec<WorkspaceSession>,
}

/// One archived session.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceSession {
    /// The session name.
    pub name: String,
    /// Whether it was the active session.
    #[serde(default)]
    pub active: bool,
    /// The session directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Host this session was saved from. Absent means the attached server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// Project tag (`phux.session.project/v1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project: Option<String>,
    /// The project a person linked the session into (`phux project link`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_link: Option<String>,
    /// The session's command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// Its windows.
    #[serde(default)]
    pub windows: Vec<WorkspaceWindow>,
}

/// One archived window.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspaceWindow {
    /// The window name.
    pub name: String,
    /// Whether it was the session's active window.
    #[serde(default)]
    pub active: bool,
    /// Its split tree; absent places the panes in order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<WorkspaceLayoutNode>,
    /// Its panes, which the layout indexes.
    #[serde(default)]
    pub panes: Vec<WorkspacePane>,
}

/// One archived pane.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct WorkspacePane {
    /// Whether it was the window's active pane.
    #[serde(default)]
    pub active: bool,
    /// Its title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Its working directory.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cwd: Option<String>,
    /// Its command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub command: Option<Vec<String>>,
    /// The resumable agent session it ran.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_session: Option<WorkspaceAgentSession>,
    /// Explicit SDK owner recipe; never inferred from a terminal command.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "crate::agent::document::object")]
    pub native_launch: Option<phux_protocol::native_agent::SpawnNativeAgent>,
    /// Extra environment for this pane's process. Written by a project
    /// recipe; `archive export` never captures a live pane's env.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub env: BTreeMap<String, String>,
    /// Its width in cells.
    #[serde(default)]
    pub cols: u16,
    /// Its height in cells.
    #[serde(default)]
    pub rows: u16,
}

/// The agent session an archived pane resumes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
#[expect(
    clippy::struct_field_names,
    reason = "the archive mirrors the versioned L3 provenance schema"
)]
pub struct WorkspaceAgentSession {
    /// The plugin that owns the integration.
    pub plugin_id: String,
    /// The integration within the plugin.
    pub integration_id: String,
    /// The agent's own session id.
    pub native_id: String,
}

/// A window's split tree.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum WorkspaceLayoutNode {
    /// A leaf.
    Pane {
        /// Index into the window's panes.
        pane: usize,
    },
    /// A split of two subtrees.
    Split {
        /// The split direction.
        dir: WorkspaceSplitDir,
        /// The left (or top) subtree's share.
        ratio: f32,
        /// The left (or top) subtree.
        left: Box<Self>,
        /// The right (or bottom) subtree.
        right: Box<Self>,
    },
}

/// A split direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WorkspaceSplitDir {
    /// Side by side.
    Horizontal,
    /// Stacked.
    Vertical,
}

/// What `archive import` prints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RestoreSummary {
    /// Summary schema.
    pub schema_version: u8,
    /// The sessions imported.
    pub restored: Vec<String>,
    /// Archived sessions a session of the same name already covers.
    pub skipped_existing: Vec<String>,
    /// Sessions whose restore failed partway through. Each one was rolled
    /// back (every pane created for it so far, killed) before moving on to
    /// the next session: a failure never leaves a half-restored session
    /// behind, and never aborts the rest of the archive.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub failed: Vec<FailedRestore>,
    /// Non-fatal notices against an otherwise-restored session — today,
    /// only "an archived native agent session could not be resumed; this
    /// pane got a plain shell instead".
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<RestoreWarning>,
}

/// A session the import could not create.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct FailedRestore {
    /// The session.
    pub name: String,
    /// Why.
    pub reason: String,
}

/// A non-fatal notice against an imported session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, JsonSchema)]
pub struct RestoreWarning {
    /// The session.
    pub session: String,
    /// What happened.
    pub message: String,
}
