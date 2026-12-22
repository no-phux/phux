//! How a tab divides its rectangle: a tree of [`Split`]s whose leaves are
//! [`Stack`]s.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::keys::BlockKey;
use super::open::Extra;

/// Most levels in a tab's layout, counting the leaf. A server refuses a
/// deeper one.
pub const MAX_LAYOUT_DEPTH: usize = 64;

/// A tab's layout, or part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "LayoutNode_{L}")]
pub enum LayoutNode<L> {
    /// One spot.
    Leaf(L),
    /// Two parts with a divider between them.
    Split(Box<Split<L>>),
}

/// A rectangle divided in two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Split_{L}")]
pub struct Split<L> {
    /// How the two sides are arranged.
    pub axis: Axis,
    /// The first side's part.
    pub share: Share,
    /// The left or upper side.
    pub first: LayoutNode<L>,
    /// The right or lower side.
    pub second: LayoutNode<L>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// How a split arranges its two sides. 1.x used "horizontal" and "vertical"
/// with opposite meanings in different places, so neither word appears here.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

/// A side of a block or a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// To the left.
    Left,
    /// To the right.
    Right,
    /// Above.
    Above,
    /// Below.
    Below,
}

impl Side {
    /// The axis a split takes to put something on this side.
    #[must_use]
    pub const fn axis(self) -> Axis {
        match self {
            Self::Left | Self::Right => Axis::Row,
            Self::Above | Self::Below => Axis::Column,
        }
    }

    /// Whether this side comes first along its axis.
    #[must_use]
    pub const fn is_first(self) -> bool {
        matches!(self, Self::Left | Self::Above)
    }

    /// The other side of the same axis.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::Left => Self::Right,
            Self::Right => Self::Left,
            Self::Above => Self::Below,
            Self::Below => Self::Above,
        }
    }
}

/// The first (left or upper) side's part of a split, out of
/// [`Share::WHOLE`]: 1 to 9,999. An integer, so it has no NaN and compares
/// exactly.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(try_from = "u16", into = "u16")]
pub struct Share(u16);

/// A share outside 1 to 9,999.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a share is 1 to 9999, got {0}")]
pub struct ShareError(pub u16);

impl Share {
    /// What a share is a part of.
    pub const WHOLE: u16 = 10_000;
    /// An even split.
    pub const HALF: Self = Self(Self::WHOLE / 2);

    /// Check `part` and wrap it.
    ///
    /// # Errors
    ///
    /// [`ShareError`] outside 1 to 9,999.
    pub const fn new(part: u16) -> Result<Self, ShareError> {
        if part == 0 || part >= Self::WHOLE {
            return Err(ShareError(part));
        }
        Ok(Self(part))
    }

    /// The first side's part of [`Self::WHOLE`].
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }

    /// The second side's part.
    #[must_use]
    pub const fn rest(self) -> Self {
        Self(Self::WHOLE - self.0)
    }
}

impl TryFrom<u16> for Share {
    type Error = ShareError;

    fn try_from(part: u16) -> Result<Self, ShareError> {
        Self::new(part)
    }
}

impl From<Share> for u16 {
    fn from(share: Share) -> Self {
        share.0
    }
}

/// Blocks sharing one spot, in strip order. Never empty, and usually exactly
/// one.
///
/// Every spot is a stack, even a single block's, so code that asks what a
/// spot holds can't forget the ones behind the front.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "StackRow", into = "StackRow")]
#[schemars(with = "StackRow")]
pub struct Stack {
    blocks: Vec<BlockKey>,
    /// Always a valid index of `blocks`.
    front: u16,
    extra: Extra,
}

/// Blocks sharing one spot, in strip order. Never empty.
#[derive(Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "Stack")]
struct StackRow {
    /// The blocks, hidden ones included.
    blocks: Vec<BlockKey>,
    /// Which of them a client shows when its user has not chosen one.
    front: u16,
    #[serde(flatten)]
    extra: Extra,
}

/// Why a stack was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum StackError {
    /// It holds no blocks.
    #[error("a stack is never empty")]
    Empty,
    /// It holds more blocks than its front can number.
    #[error("a stack holds at most {} blocks", u16::MAX)]
    Full,
    /// Its front is past its last block.
    #[error("front {0} is past the last block")]
    Front(u16),
}

impl TryFrom<StackRow> for Stack {
    type Error = StackError;

    fn try_from(row: StackRow) -> Result<Self, StackError> {
        let mut stack = Self::new(row.blocks, row.front)?;
        stack.extra = row.extra;
        Ok(stack)
    }
}

impl From<Stack> for StackRow {
    fn from(stack: Stack) -> Self {
        Self {
            blocks: stack.blocks,
            front: stack.front,
            extra: stack.extra,
        }
    }
}

impl From<BlockKey> for Stack {
    /// One block, alone in its spot.
    fn from(block: BlockKey) -> Self {
        Self {
            blocks: vec![block],
            front: 0,
            extra: Extra::new(),
        }
    }
}

impl Stack {
    /// `blocks` in strip order, with `blocks[front]` in front.
    ///
    /// # Errors
    ///
    /// [`StackError`] for no blocks, too many, or a front past the last.
    pub fn new(blocks: Vec<BlockKey>, front: u16) -> Result<Self, StackError> {
        if blocks.is_empty() {
            return Err(StackError::Empty);
        }
        if blocks.len() > usize::from(u16::MAX) {
            return Err(StackError::Full);
        }
        if usize::from(front) >= blocks.len() {
            return Err(StackError::Front(front));
        }
        Ok(Self {
            blocks,
            front,
            extra: Extra::new(),
        })
    }

    /// Every block here, in front or not, in strip order. There is
    /// deliberately no accessor that returns only the visible one without
    /// saying so.
    #[must_use]
    pub fn blocks(&self) -> &[BlockKey] {
        &self.blocks
    }

    /// The block a client shows when its user has not chosen one. Each
    /// client's own choice is private to it.
    #[must_use]
    pub fn default_front(&self) -> BlockKey {
        self.blocks[usize::from(self.front)]
    }

    /// Whether `block` is here, in front or not.
    #[must_use]
    pub fn holds(&self, block: BlockKey) -> bool {
        self.blocks.contains(&block)
    }

    /// Fields this build does not know.
    #[must_use]
    pub const fn extra(&self) -> &Extra {
        &self.extra
    }
}
