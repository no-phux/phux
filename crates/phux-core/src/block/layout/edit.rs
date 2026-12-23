//! Edits to a tab's layout.

use thiserror::Error;

use super::{BlockKey, LayoutNode, MAX_LAYOUT_DEPTH, Share, Side, Split, Stack, StackError};

/// Why a layout edit was refused. The layout is unchanged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum LayoutError {
    /// The layout does not hold a block the edit names.
    #[error("block {0} is not in this tab")]
    NotHere(BlockKey),
    /// The layout already holds the block to add.
    #[error("block {0} is already in this tab")]
    AlreadyHere(BlockKey),
    /// No divider separates two blocks: they are one, or share a stack.
    #[error("no divider separates {0} and {1}")]
    NoDivider(BlockKey, BlockKey),
    /// The layout would nest past [`MAX_LAYOUT_DEPTH`].
    #[error("a tab nests at most {MAX_LAYOUT_DEPTH} levels")]
    TooDeep,
    /// The stack would be invalid.
    #[error(transparent)]
    Stack(#[from] StackError),
}

impl LayoutNode<Stack> {
    /// Every block here, first sides first, the hidden ones of each stack
    /// included.
    pub fn blocks(&self) -> impl Iterator<Item = BlockKey> {
        self.leaves()
            .into_iter()
            .flat_map(|stack| stack.blocks().iter().copied())
    }

    /// Whether any stack here holds `block`, in front or not.
    #[must_use]
    pub fn holds(&self, block: BlockKey) -> bool {
        self.stack_of(block).is_some()
    }

    /// The stack that holds `block`.
    #[must_use]
    pub fn stack_of(&self, block: BlockKey) -> Option<&Stack> {
        self.leaves().into_iter().find(|stack| stack.holds(block))
    }

    /// Put `block` in a new spot on one side of `beside`'s whole stack.
    /// `share` is the new divider's, [`Share::HALF`] if absent.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when `beside` is not here, `block` already is, or the
    /// layout would nest too deep.
    pub fn insert_beside(
        &mut self,
        block: BlockKey,
        beside: BlockKey,
        side: Side,
        share: Option<Share>,
    ) -> Result<(), LayoutError> {
        self.check_new(block)?;
        let mut edited = self.clone();
        let leaf = edited
            .leaf_mut(beside)
            .ok_or(LayoutError::NotHere(beside))?;
        *leaf = leaf.clone().beside(block, side, share);
        self.accept(edited)
    }

    /// Put `block` along a whole side, beside everything here.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when `block` is already here or the layout would nest
    /// too deep.
    pub fn insert_edge(
        &mut self,
        block: BlockKey,
        side: Side,
        share: Option<Share>,
    ) -> Result<(), LayoutError> {
        self.check_new(block)?;
        let edited = self.clone().beside(block, side, share);
        self.accept(edited)
    }

    /// Put `block` in `with`'s stack, right after it in strip order. The
    /// stack's front stays as it was.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when `with` is not here, `block` already is, or the
    /// stack is full.
    pub fn stack_with(&mut self, block: BlockKey, with: BlockKey) -> Result<(), LayoutError> {
        self.check_new(block)?;
        let stack = self.stack_mut(with).ok_or(LayoutError::NotHere(with))?;
        Ok(stack.insert_after(block, with)?)
    }

    /// The layout without `block`; `None` when it was the last one. A spot
    /// left empty goes to its neighbor across the divider.
    ///
    /// # Errors
    ///
    /// [`LayoutError::NotHere`] when `block` is not here.
    pub fn without(&self, block: BlockKey) -> Result<Option<Self>, LayoutError> {
        if !self.holds(block) {
            return Err(LayoutError::NotHere(block));
        }
        Ok(self.retain(|b| b != block))
    }

    /// The layout with only the blocks `keep` accepts, every other spot
    /// collapsed; `None` when none is left.
    #[must_use]
    pub fn retain(&self, keep: impl Fn(BlockKey) -> bool) -> Option<Self> {
        self.filter_map(&mut |stack| stack.filter(&keep))
    }

    /// Exchange the spots of two blocks here, each taking the other's place
    /// in its stack.
    ///
    /// # Errors
    ///
    /// [`LayoutError::NotHere`] when either is not here.
    pub fn swap(&mut self, a: BlockKey, b: BlockKey) -> Result<(), LayoutError> {
        self.check_here(a)?;
        self.check_here(b)?;
        self.exchange(&|block| match block {
            _ if block == a => b,
            _ if block == b => a,
            _ => block,
        });
        Ok(())
    }

    /// Give `old`'s exact spot to `new`, as one half of a swap between tabs.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when `old` is not here or `new` already is.
    pub fn replace(&mut self, old: BlockKey, new: BlockKey) -> Result<(), LayoutError> {
        self.check_here(old)?;
        self.check_new(new)?;
        self.exchange(&|block| if block == old { new } else { block });
        Ok(())
    }

    /// Move the one divider that separates `a` and `b`, given in either
    /// order.
    ///
    /// # Errors
    ///
    /// [`LayoutError`] when either is not here or no divider separates them.
    pub fn set_divider(
        &mut self,
        a: BlockKey,
        b: BlockKey,
        share: Share,
    ) -> Result<(), LayoutError> {
        self.check_here(a)?;
        self.check_here(b)?;
        self.split_between(a, b)
            .ok_or(LayoutError::NoDivider(a, b))?
            .share = share;
        Ok(())
    }

    /// Make `block` its stack's default front.
    ///
    /// # Errors
    ///
    /// [`LayoutError::NotHere`] when it is not here.
    pub fn set_front(&mut self, block: BlockKey) -> Result<(), LayoutError> {
        self.stack_mut(block)
            .ok_or(LayoutError::NotHere(block))?
            .bring_forward(block);
        Ok(())
    }

    fn check_here(&self, block: BlockKey) -> Result<(), LayoutError> {
        if self.holds(block) {
            return Ok(());
        }
        Err(LayoutError::NotHere(block))
    }

    fn check_new(&self, block: BlockKey) -> Result<(), LayoutError> {
        if self.holds(block) {
            return Err(LayoutError::AlreadyHere(block));
        }
        Ok(())
    }

    /// Become `edited` unless it nests too deep.
    fn accept(&mut self, edited: Self) -> Result<(), LayoutError> {
        if edited.depth() > MAX_LAYOUT_DEPTH {
            return Err(LayoutError::TooDeep);
        }
        *self = edited;
        Ok(())
    }

    /// `self` with `block` on one side of it.
    fn beside(self, block: BlockKey, side: Side, share: Option<Share>) -> Self {
        let new = Self::Leaf(block.into());
        let (first, second) = if side.is_first() {
            (new, self)
        } else {
            (self, new)
        };
        Self::split(side.axis(), share.unwrap_or(Share::HALF), first, second)
    }

    /// The leaf whose stack holds `block`.
    fn leaf_mut(&mut self, block: BlockKey) -> Option<&mut Self> {
        if matches!(self, Self::Leaf(stack) if stack.holds(block)) {
            return Some(self);
        }
        let Self::Split(split) = self else {
            return None;
        };
        let Split { first, second, .. } = &mut **split;
        first.leaf_mut(block).or_else(|| second.leaf_mut(block))
    }

    fn stack_mut(&mut self, block: BlockKey) -> Option<&mut Stack> {
        match self.leaf_mut(block)? {
            Self::Leaf(stack) => Some(stack),
            Self::Split(_) => None,
        }
    }

    /// The deepest split that holds both blocks, if they are on opposite
    /// sides of it.
    fn split_between(&mut self, a: BlockKey, b: BlockKey) -> Option<&mut Split<Stack>> {
        let Self::Split(split) = self else {
            return None;
        };
        match (split.first.holds(a), split.first.holds(b)) {
            (true, true) => split.first.split_between(a, b),
            (false, false) => split.second.split_between(a, b),
            _ => Some(split),
        }
    }

    fn exchange(&mut self, with: &impl Fn(BlockKey) -> BlockKey) {
        match self {
            Self::Leaf(stack) => stack.exchange(with),
            Self::Split(split) => {
                split.first.exchange(with);
                split.second.exchange(with);
            }
        }
    }
}
