//! How a block is named: its permanent reference and its short alias.

use std::fmt;

use serde::{Deserialize, Serialize};

use crate::keys::{AuthorityId, BlockKey};

/// One host's permanent id.
pub type HostKey = AuthorityId;

/// A block from anywhere: the only form ever stored as a reference.
///
/// The key is the same on every host that knows the block; the host says
/// where it lives. Closed: an unknown field is an error, because dropping
/// it could name another block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BlockRef {
    /// The host it lives on.
    pub host: HostKey,
    /// The block.
    pub block: BlockKey,
}

/// `@N`, for typing. Unique on its host and never reused, even after a
/// restart: the next value is stored. Never stored as a reference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Alias(pub u32);

impl fmt::Display for Alias {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "@{}", self.0)
    }
}
