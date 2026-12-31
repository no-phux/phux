//! [`Session`] and [`Tab`]: how blocks are grouped and laid out.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::keys::{Revision, SessionKey, Stamp, TabKey};
use super::layout::{LayoutNode, Stack};
use super::open::{Extra, Kept, Open};
use super::record::Notices;

/// A named group of blocks. Which blocks is written on each block; the
/// session orders its tabs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Session {
    /// Names it forever.
    pub key: SessionKey,
    /// Unique among this host's sessions.
    pub name: String,
    /// Whether it survives empty.
    pub lifetime: SessionLifetime,
    /// An imported session waiting for someone to accept it. Not the host's
    /// own intake session.
    #[serde(default)]
    pub awaiting: bool,
    /// Its rank among this host's sessions, set when people move it. Without
    /// one it stands at [`Self::created`] times 4096, so a new one is last.
    /// Every list sorts by rank and then by key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub place: Option<u64>,
    /// What a person hears of a block that is made in it, unless the request
    /// says otherwise. Left out while nobody changed it.
    #[serde(default, skip_serializing_if = "Notices::are_on")]
    pub notices: Open<Notices>,
    /// Its tabs, in order.
    pub tabs: Vec<TabKey>,
    /// Rises with every change to anything a reader of the whole session
    /// sees: the session, its tabs, places and closes, and its blocks, names
    /// included.
    ///
    /// A counter kept beside the record, not part of it. Raising it leaves
    /// [`Self::revision`] alone, so an edit to a tab makes no caller's
    /// expected revision stale, and it rises even when [`Self::needs`] names
    /// something unknown.
    pub view: u64,
    /// Descriptive attributes. No request replaces the repository in them;
    /// code that does must also drop `repository` from their `extra`, or
    /// what a newer build said about the old one stays.
    pub attrs: Kept<Attrs>,
    /// When it was made.
    pub created: Stamp,
    /// Feature names a build must know to change this row.
    #[serde(default)]
    pub needs: BTreeSet<String>,
    /// Bumps on every committed change to this record except [`Self::view`].
    pub revision: Revision,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One screen of blocks. It has its own revision, so edits to different tabs
/// don't collide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Tab {
    /// Names it forever.
    pub key: TabKey,
    /// The session whose order holds it.
    pub session: SessionKey,
    /// Absent means absent. Clients work out a title and never write it
    /// back.
    pub name: Option<String>,
    /// No close or move may empty it.
    #[serde(default)]
    pub locked: bool,
    /// Its blocks. Never empty, because no [`Stack`] is.
    pub layout: LayoutNode<Stack>,
    /// Feature names a build must know to change this row.
    #[serde(default)]
    pub needs: BTreeSet<String>,
    /// Bumps on every committed change to this record.
    pub revision: Revision,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Whether a session survives empty.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum SessionLifetime {
    /// It does.
    #[default]
    Persistent,
    /// It ends when its last block leaves.
    Ephemeral,
}

/// What describes a session. None of it organizes or authorizes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Attrs {
    /// Free-text project label.
    #[serde(default)]
    pub project: Option<String>,
    /// Directory new blocks start in.
    #[serde(default)]
    pub directory: Option<String>,
    /// Host label shown beside the name.
    #[serde(default)]
    pub host_label: Option<String>,
    /// The repository it was made in.
    #[serde(default)]
    pub repository: Option<Box<Repository>>,
    /// Opaque mission task id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mission_task: Option<String>,
    /// The project it was explicitly linked into.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub project_link: Option<String>,
}

/// A repository, as the client that made the session saw it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Repository {
    /// The same for every checkout of it.
    pub id: String,
    /// Its name.
    pub name: String,
    /// The checkout's directory.
    pub checkout: String,
    /// The branch.
    #[serde(default)]
    pub branch: Option<String>,
    /// Whether the checkout is a linked worktree.
    #[serde(default)]
    pub linked_worktree: bool,
    /// The host it is on.
    #[serde(default)]
    pub host: Option<String>,
}
