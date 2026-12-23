//! What a whole 1.x layout says of one tab or block.

use serde::{Deserialize, Serialize};

use crate::block::layout::{LayoutNode, Stack};
use crate::block::names::FlavorRef;
use crate::keys::{BlockKey, TabKey};

#[cfg(doc)]
use super::Op;

/// A block a 1.x layout shows from another host ([`Op::SessionArrange`]). All
/// it knows of it is where it was, so it becomes [`crate::block::Home::Unmatched`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntry {
    /// Its key here. The adapter works it out from what the layout says, the
    /// same every time.
    pub key: BlockKey,
    /// What it is taken to be, until it is matched.
    pub made_by: FlavorRef,
    /// The host's 1.x name.
    pub host_name: String,
    /// Its number there, which may mean another block by now.
    pub old_id: u32,
}

/// A tab in a whole layout ([`Op::SessionArrange`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArrangedTab {
    /// Its key, chosen by the client that made it.
    pub key: TabKey,
    /// Its name.
    pub name: Option<String>,
    /// Its blocks, all of this session.
    pub layout: LayoutNode<Stack>,
}
