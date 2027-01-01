//! The choices in what a client sends.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::v2::keys::BlockRef;
use crate::v2::names::CreatorName;
use crate::v2::open::Kept;
use crate::v2::party::Attribution;
use crate::v2::value::open_byte;

/// The attached caller that speaks.
pub(super) type Caller = Option<u32>;

/// The field that every request has in common, for a hub to fill in.
pub(super) type AskedBy = Option<Box<Kept<Attribution>>>;

open_byte! {
    /// What kind of input it is. The server needs this to resume typing after
    /// a dropped link, to know that someone types, and to pick who sizes the
    /// block. It never reads the input itself.
    pub enum Act {
        /// Keys.
        Typed = 1,
        /// A paste.
        Pasted = 2,
        /// A mouse or a finger.
        Pointer = 3,
        /// The keyboard came or went.
        Focus = 4,
        /// A program, not a person at this client.
        Program = 5,
    }
}

impl Act {
    /// Whether it counts as typing: for resuming after a dropped link, for
    /// knowing that someone types, and for who sizes the block.
    ///
    /// One this build does not know does. Otherwise a client could hide
    /// typing behind a word of its own, and what it typed would be lost or
    /// typed twice after a dropped link.
    #[must_use]
    pub const fn is_typing(self) -> bool {
        matches!(self, Self::Typed | Self::Pasted | Self::Other(_))
    }
}

open_byte! {
    /// What to do about owning a size or a lease.
    pub enum Hold {
        /// Take it.
        Take = 1,
        /// Give it up.
        Release = 2,
        /// Take it, and keep it when someone types elsewhere.
        Pin = 3,
        /// Keep it only until someone types elsewhere.
        Unpin = 4,
    }
}

/// What a method is asked of.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The server itself: host work such as files, forwards, approvals and
    /// upgrades.
    Host,
    /// A block.
    Block(BlockRef),
    /// A creator.
    Creator(CreatorName),
}
