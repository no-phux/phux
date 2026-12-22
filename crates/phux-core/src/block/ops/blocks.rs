//! Requests that change what a block says about itself.

use super::answer::Refusal;
use super::work::Work;
use crate::block::ids::BlockRef;
use crate::block::model::shown_with;
use crate::block::party::ActsFor;
use crate::block::record::{Block, Detached, Why};
use crate::block::request::Op;
use crate::block::rule::Record;
use crate::block::run::CloseTarget;
use crate::keys::BlockKey;

impl Work<'_> {
    pub(super) fn block_op(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::BlockRename { block, name } => {
                self.may_edit(Record::Block(*block))?;
                self.block_mut(*block)?.name.clone_from(name);
                Ok(())
            }
            Op::SetReach { block, reach } => {
                self.may_edit(Record::Block(*block))?;
                self.block_mut(*block)?.reach = *reach;
                Ok(())
            }
            Op::SetActsFor { block, acts_for } => self.set_acts_for(*block, acts_for),
            Op::Rebind {
                block,
                bound_to,
                runs_in,
            } => self.rebind(*block, *bound_to, *runs_in),
            // What it says now may contradict how the block is: placed, but
            // with nothing to show. The rules then refuse it and the old
            // facts stand until the block fits the new ones.
            Op::SetFacts { block, facts } => {
                self.understood(&Record::Block(*block))?;
                self.block_mut(*block)?.facts = (*facts).into();
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Refuse unless the caller is the server or the block's own creator.
    pub(super) fn speaks_for(&self, block: &Block) -> Result<(), Refusal> {
        if self.caller.is_server() || self.caller.made(block) {
            return Ok(());
        }
        Err(Refusal::NotTheOwner)
    }

    fn set_acts_for(&mut self, key: BlockKey, acts_for: &ActsFor) -> Result<(), Refusal> {
        let block = self.block(key)?;
        self.speaks_for(block)?;
        self.understood(&Record::Block(key))?;
        if block.external.is_none() {
            return Err(Refusal::Invalid(
                "only an announced block changes whom it acts for",
            ));
        }
        let acts_for = match acts_for {
            ActsFor::One(who) if !self.caller.is_server() => ActsFor::One(self.vouched(who).into()),
            other => other.clone(),
        };
        self.block_mut(key)?.acts_for = acts_for.into();
        Ok(())
    }

    /// Tie a block to others anew. It goes to its new parent's session, with
    /// what is bound to it, and is shown with the new block if it was shown
    /// with the old one. A block with a spot of its own keeps it, so it can't
    /// change session.
    fn rebind(
        &mut self,
        key: BlockKey,
        bound_to: Option<BlockKey>,
        runs_in: Option<BlockRef>,
    ) -> Result<(), Refusal> {
        let block = self.block(key)?.clone();
        self.speaks_for(&block)?;
        self.understood(&Record::Block(key))?;
        self.block_mut(key)?.bound_to = None;
        if let Some(parent) = bound_to {
            self.not_closing(CloseTarget::Block(parent))?;
            let session = self.block(parent)?.session;
            if session != block.session {
                self.not_closing(CloseTarget::Session(session))?;
                if block.detached.is_none() {
                    return Err(Refusal::Bound(key));
                }
                for follower in self.followers(&[key], false)? {
                    self.block_mut(follower)?.session = session;
                }
            }
        }
        let was_in = [
            block.bound_to,
            block.runs_in.and_then(|r| self.model.local(r)),
        ];
        let is_in = runs_in.and_then(|r| self.model.local(r)).or(bound_to);
        let follows = shown_with(&block).is_some_and(|host| was_in.contains(&Some(host)));
        let since = self.now;
        let block = self.block_mut(key)?;
        block.bound_to = bound_to;
        block.runs_in = runs_in;
        if follows && shown_with(block) != is_in {
            let why = is_in.map_or(Why::NotPlaced, |block| Why::ShownWith { block });
            let why = why.into();
            block.detached = Some(Detached { why, since }.into());
        }
        Ok(())
    }
}
