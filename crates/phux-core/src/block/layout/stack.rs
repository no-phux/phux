//! [`Stack`]: blocks sharing one spot.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::block::map::step;
use crate::block::open::Extra;
use crate::keys::BlockKey;

/// Blocks sharing one spot, in strip order. Never empty, and usually exactly
/// one.
///
/// Every spot is a stack, even a single block's, so code that asks what a
/// spot holds can't forget the ones behind the front.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "StackRow", into = "StackRow")]
pub struct Stack {
    blocks: Vec<BlockKey>,
    /// Always a valid index of `blocks`.
    front: u16,
    extra: Extra,
}

/// [`Stack`] as stored, before its rules are checked.
#[derive(Serialize, Deserialize)]
struct StackRow {
    blocks: Vec<BlockKey>,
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

    /// The stack with only the blocks `keep` accepts; `None` when none is
    /// left. A front that goes is replaced by the next block in strip order,
    /// or the last.
    #[must_use]
    pub fn filter(&self, keep: impl Fn(BlockKey) -> bool) -> Option<Self> {
        self.blocks.iter().for_each(|_| step());
        let front = usize::from(self.front);
        let ahead = self.blocks[..front].iter().filter(|b| keep(**b)).count();
        let blocks: Vec<_> = self.blocks.iter().copied().filter(|b| keep(*b)).collect();
        let front = ahead.min(blocks.len().checked_sub(1)?);
        Some(Self {
            blocks,
            front: u16::try_from(front).ok()?,
            extra: self.extra.clone(),
        })
    }

    /// Put `block` right after `after`, behind the front. Unchanged when
    /// full or when `after` is not here.
    pub(super) fn insert_after(
        &mut self,
        block: BlockKey,
        after: BlockKey,
    ) -> Result<(), StackError> {
        if self.blocks.len() >= usize::from(u16::MAX) {
            return Err(StackError::Full);
        }
        if let Some(at) = self.blocks.iter().position(|b| *b == after) {
            self.blocks.insert(at + 1, block);
            self.front += u16::from(at < usize::from(self.front));
        }
        Ok(())
    }

    /// Put `block` in front, if it is here.
    pub(super) fn bring_forward(&mut self, block: BlockKey) {
        let at = self.blocks.iter().position(|b| *b == block);
        if let Some(at) = at.and_then(|at| u16::try_from(at).ok()) {
            self.front = at;
        }
    }

    /// Replace each block with what `with` returns for it.
    pub(super) fn exchange(&mut self, with: &impl Fn(BlockKey) -> BlockKey) {
        for block in &mut self.blocks {
            *block = with(*block);
        }
    }
}
