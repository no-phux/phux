//! `sessions.record`, `resources.record` and `arrangements.record`, and the
//! names the indexed columns beside them use. Counters are bare numbers and
//! times are milliseconds since the Unix epoch.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use super::Key;
use super::launch::LaunchSpec;

#[derive(Serialize, Deserialize)]
pub(crate) struct Session {
    pub(crate) key: Key,
    pub(crate) name: String,
    pub(crate) lifetime: SessionLifetime,
    #[serde(default)]
    pub(crate) awaiting_organization: bool,
    pub(crate) members: Vec<Key>,
    #[serde(default)]
    pub(crate) arrangement: Option<Key>,
    #[serde(default)]
    pub(crate) attrs: Attrs,
    pub(crate) created: u64,
    pub(crate) revision: u64,
    #[serde(default)]
    pub(crate) recent: Option<Key>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SessionLifetime {
    Persistent,
    Ephemeral,
}

impl SessionLifetime {
    /// The `sessions.lifetime` column.
    #[cfg(test)]
    pub(crate) const fn column(self) -> &'static str {
        match self {
            Self::Persistent => "persistent",
            Self::Ephemeral => "ephemeral",
        }
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(crate) struct Attrs {
    #[serde(default)]
    pub(crate) project: Option<String>,
    #[serde(default)]
    pub(crate) directory: Option<PathBuf>,
    #[serde(default)]
    pub(crate) host_label: Option<String>,
    #[serde(default)]
    pub(crate) repository: Option<Box<SessionProject>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) mission_task: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) project_link: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct SessionProject {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) checkout: String,
    #[serde(default)]
    pub(crate) branch: Option<String>,
    #[serde(default)]
    pub(crate) linked_worktree: bool,
    #[serde(default)]
    pub(crate) host: Option<String>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Resource {
    pub(crate) key: Key,
    pub(crate) session: Key,
    #[serde(default)]
    pub(crate) name: Option<String>,
    pub(crate) kind: ResourceKind,
    pub(crate) provenance: Provenance,
    #[serde(default)]
    pub(crate) launch: Option<LaunchSpec>,
    pub(crate) on_exit: ExitPolicy,
    #[serde(default)]
    pub(crate) durable_result: bool,
    #[serde(default)]
    pub(crate) activation: Option<Activation>,
    pub(crate) revision: u64,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ResourceKind {
    Terminal,
    AgentSession,
    AccessibilityTree,
    PixelSurface,
    Document,
    Process,
}

impl ResourceKind {
    /// The `resources.kind` column. It spells names with `-`, the record
    /// with `_`.
    #[cfg(test)]
    pub(crate) const fn column(self) -> &'static str {
        match self {
            Self::Terminal => "terminal",
            Self::AgentSession => "agent-session",
            Self::AccessibilityTree => "accessibility-tree",
            Self::PixelSurface => "pixel-surface",
            Self::Document => "document",
            Self::Process => "process",
        }
    }
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Provenance {
    pub(crate) created_by: Actor,
    pub(crate) operation: Key,
    #[serde(default)]
    pub(crate) parent: Option<Key>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Actor {
    pub(crate) principal: PrincipalId,
    #[serde(default)]
    pub(crate) client: Option<String>,
    #[serde(default)]
    pub(crate) on_behalf_of: Option<PrincipalId>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PrincipalId {
    Owner,
    Credential(String),
    System,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExitPolicy {
    Remove,
    Retain,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Activation {
    pub(crate) id: u64,
    pub(crate) instance: Key,
    pub(crate) state: ExecState,
    pub(crate) started: u64,
    #[serde(default)]
    pub(crate) ended: Option<u64>,
    #[serde(default)]
    pub(crate) outcome: Option<Outcome>,
    #[serde(default)]
    pub(crate) host_proc: Option<ProcIdentity>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) diagnostic: Option<LaunchDiagnostic>,
}

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ExecState {
    Starting,
    Running,
    Stopping,
    Completed,
    Failed,
    Lost,
    Abandoned,
}

impl ExecState {
    /// The `resources.exec_state` column.
    #[cfg(test)]
    pub(crate) const fn column(self) -> &'static str {
        match self {
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Stopping => "stopping",
            Self::Completed => "completed",
            Self::Failed => "failed",
            Self::Lost => "lost",
            Self::Abandoned => "abandoned",
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Outcome {
    Exit(ExitOutcome),
    Unobserved,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ExitOutcome {
    pub(crate) status: Option<i32>,
    pub(crate) signal: Option<i32>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct ProcIdentity {
    pub(crate) pid: i32,
    pub(crate) pgid: i32,
    pub(crate) start_raw: u64,
    pub(crate) boot_id: [u8; 16],
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LaunchStage {
    Pty,
    Spawn,
    Cwd,
    Exec,
    Handshake,
    Engine,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct LaunchDiagnostic {
    pub(crate) stage: LaunchStage,
    pub(crate) errno: Option<i32>,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Arrangement {
    pub(crate) key: Key,
    pub(crate) owner: ArrangementOwner,
    pub(crate) groups: Vec<Group>,
    pub(crate) revision: u64,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ArrangementOwner {
    Session(Key),
    Workspace(Key),
}

#[derive(Serialize, Deserialize)]
pub(crate) struct Group {
    pub(crate) id: [u8; 16],
    #[serde(default)]
    pub(crate) name: Option<String>,
    pub(crate) tree: LayoutNode,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(crate) locked: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum LayoutNode {
    Leaf(EntryRef),
    Split {
        dir: SplitDir,
        ratio: f32,
        left: Box<Self>,
        right: Box<Self>,
    },
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SplitDir {
    Horizontal,
    Vertical,
}

#[derive(Serialize, Deserialize)]
pub(crate) struct EntryRef {
    pub(crate) entry: [u8; 16],
    pub(crate) target: EntryTarget,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) tabs: Vec<Self>,
    #[serde(default, skip_serializing_if = "is_default")]
    pub(crate) shown_at: u16,
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum EntryTarget {
    Member(Key),
    Satellite { host: String, id: u32 },
}
