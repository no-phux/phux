//! A person marks a block as unread, to come back to it.

use serde::{Deserialize, Serialize};

use crate::v2::BlockKey;

/// Marks blocks as if they had put something out that nobody saw.
///
/// Called with an [`Asked`], it answers `null`. Everyone hears of it as
/// [`Change::Unseen`](crate::v2::Change::Unseen), and a mark that is stronger
/// stays. A client that shows such a block now keeps the mark until it shows
/// something else and comes back. Only a person's client may ask it, as those
/// of agents and scripts have no marks.
pub const MARK: &str = "host.mark_unseen";

/// What [`MARK`] is asked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Asked {
    /// The blocks, of this host.
    pub blocks: Vec<BlockKey>,
}
