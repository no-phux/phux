//! How a tab divides its rectangle: a tree of [`Split`]s whose leaves are
//! [`Stack`]s.
//!
//! Every edit names the blocks it is about and changes nothing else. A
//! refused edit changes nothing at all.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::map::step;
use super::open::Extra;
use crate::keys::BlockKey;

mod edit;
mod stack;

pub use edit::LayoutError;
pub use stack::{Stack, StackError};

/// Most levels in a tab's layout, counting the leaf: what 1.x accepts, so
/// every tab it stored fits. Each level takes two of JSON, past
/// `serde_json`'s default limit; read a tab with [`super::read_row`].
pub const MAX_LAYOUT_DEPTH: usize = 64;

/// A tab's layout, or part of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayoutNode<L> {
    /// One spot.
    Leaf(L),
    /// Two parts with a divider between them.
    Split(Box<Split<L>>),
}

/// A rectangle divided in two.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Axis {
    /// Side by side.
    Row,
    /// One above the other.
    Column,
}

/// A side of a block or a tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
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

impl<L> LayoutNode<L> {
    /// `first` and `second` with a divider between them.
    #[must_use]
    pub fn split(axis: Axis, share: Share, first: Self, second: Self) -> Self {
        Self::Split(Box::new(Split {
            axis,
            share,
            first,
            second,
            extra: Extra::new(),
        }))
    }

    /// Every leaf, the first side of each split before the second.
    #[must_use]
    pub fn leaves(&self) -> Vec<&L> {
        fn collect<'a, L>(node: &'a LayoutNode<L>, out: &mut Vec<&'a L>) {
            match node {
                LayoutNode::Leaf(leaf) => {
                    step();
                    out.push(leaf);
                }
                LayoutNode::Split(split) => {
                    collect(&split.first, out);
                    collect(&split.second, out);
                }
            }
        }
        let mut out = Vec::new();
        collect(self, &mut out);
        out
    }

    /// Edit every leaf in place, in the order of [`Self::leaves`].
    pub(super) fn each_leaf(&mut self, edit: &mut impl FnMut(&mut L)) {
        match self {
            Self::Leaf(leaf) => edit(leaf),
            Self::Split(split) => {
                split.first.each_leaf(edit);
                split.second.each_leaf(edit);
            }
        }
    }

    /// Levels in the tree, counting the leaf: a lone leaf has one.
    #[must_use]
    pub fn depth(&self) -> usize {
        match self {
            Self::Leaf(_) => 1,
            Self::Split(split) => 1 + split.first.depth().max(split.second.depth()),
        }
    }

    /// The tree with each leaf replaced by what `keep` returns for it. A
    /// split that loses one side becomes the other; `None` when every leaf
    /// goes.
    #[must_use]
    pub fn filter_map<M>(&self, keep: &mut impl FnMut(&L) -> Option<M>) -> Option<LayoutNode<M>> {
        let split = match self {
            Self::Leaf(leaf) => {
                step();
                return keep(leaf).map(LayoutNode::Leaf);
            }
            Self::Split(split) => split,
        };
        match (split.first.filter_map(keep), split.second.filter_map(keep)) {
            (Some(first), Some(second)) => Some(LayoutNode::Split(Box::new(Split {
                axis: split.axis,
                share: split.share,
                first,
                second,
                extra: split.extra.clone(),
            }))),
            (only, None) | (None, only) => only,
        }
    }
}
