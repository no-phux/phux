//! [`Session`] and [`Tab`]: how blocks are grouped and laid out.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::layout::{LayoutNode, Stack};
use super::open::{Extra, Kept, Open};
use super::record::Notices;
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
    /// intake session, which is [`super::Model::intake`].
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
    /// Feature names a build must know to change this row
    /// ([`super::unknown_needs`]).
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

/// How far apart the ranks of two sessions made a millisecond apart are.
/// Times today's clock it stays below 2^53, which every client reads exactly.
pub(super) const RANK_STEP: u64 = 4096;

impl Session {
    /// Its rank ([`Self::place`]) and what decides between equals. A host's
    /// sessions are listed in the order of this.
    #[must_use]
    pub fn standing(&self) -> (u64, SessionKey) {
        let made = || self.created.0.saturating_mul(RANK_STEP);
        (self.place.unwrap_or_else(made), self.key)
    }
}

/// A rank for a session that goes between two, either of which may be missing.
/// Not below the later one's when there is no number between them.
pub(super) fn rank_between(ahead: Option<u64>, behind: Option<u64>) -> u64 {
    let (Some(behind), ahead) = (behind, ahead) else {
        return ahead.unwrap_or_default().saturating_add(RANK_STEP);
    };
    let from = ahead.unwrap_or_else(|| behind.saturating_sub(2 * RANK_STEP));
    let middle = from + behind.saturating_sub(from) / 2;
    if ahead == Some(middle) {
        middle.saturating_add(RANK_STEP)
    } else {
        middle
    }
}

impl Tab {
    /// Every block here, first sides first, the hidden ones of each stack
    /// included.
    pub fn blocks(&self) -> impl Iterator<Item = BlockKey> {
        self.layout.blocks()
    }
}
