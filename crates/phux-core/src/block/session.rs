//! [`Session`] and [`Tab`]: how blocks are grouped and laid out.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::layout::{LayoutNode, Stack};
use super::open::{Extra, Kept};
use crate::activation::{SessionLifetime, Stamp};
use crate::keys::{BlockKey, Revision, SessionKey, TabKey};
use crate::session::Attrs;

/// A named group of blocks. Which blocks is written on each block; the
/// session orders its tabs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    /// Names it forever.
    pub key: SessionKey,
    /// Unique among this host's sessions.
    pub name: String,
    /// Whether it survives empty.
    pub lifetime: SessionLifetime,
    /// An imported session waiting for someone to accept it. Not the host's
    /// own intake session, which is [`super::Model::intake`].
    #[serde(default)]
    pub intake: bool,
    /// Its tabs, in order.
    pub tabs: Vec<TabKey>,
    /// Rises with every change to this session's tabs, places or closes.
    pub view: u64,
    /// Descriptive attributes.
    pub attrs: Kept<Attrs>,
    /// When it was made.
    pub created: Stamp,
    /// Feature names a build must know to change this row
    /// ([`super::unknown_needs`]).
    #[serde(default)]
    pub needs: BTreeSet<String>,
    /// Bumps on every committed change to this record.
    pub revision: Revision,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One screen of blocks. It has its own revision, so edits to different tabs
/// don't collide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Feature names a build must know to change this row
    /// ([`super::unknown_needs`]).
    #[serde(default)]
    pub needs: BTreeSet<String>,
    /// Bumps on every committed change to this record.
    pub revision: Revision,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

impl Tab {
    /// Every block here, first sides first, the hidden ones of each stack
    /// included.
    pub fn blocks(&self) -> impl Iterator<Item = BlockKey> {
        self.layout.blocks()
    }
}
