//! Requests that change what a block says about itself.

use std::collections::BTreeSet;

use super::answer::Refusal;
use super::open::vouched;
use super::work::Work;
use crate::actor::Verb;
use crate::block::ids::BlockRef;
use crate::block::model::shown_with;
use crate::block::names::TagName;
use crate::block::party::Role;
use crate::block::record::{Block, Detached, Home, MAX_TAGS, Why};
use crate::block::request::Op;
use crate::block::rule::Record;
use crate::block::run::CloseTarget;
use crate::keys::BlockKey;

impl Work<'_> {
    pub(super) fn block_op(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::BlockRename { block, name, apart } => {
                self.may_edit(Record::Block(*block))?;
                let creator = self.caller.made(self.block(*block)?);
                let name = match (name, apart) {
                    (Some(name), Some(apart)) => {
                        let held = self.block(*block)?.name.as_ref();
                        if held.is_some() && held != apart.had.as_ref() {
                            return Ok(());
                        }
                        Some(self.name_apart(*block, name)?)
                    }
                    _ => name.clone(),
                };
                let mut block = self.block_mut(*block)?;
                // What someone decided is not its creator's to change.
                if creator && block.chosen.name {
                    return Ok(());
                }
                block.name = name;
                block.chosen.name = !creator;
                Ok(())
            }
            Op::BlockTag { block, add, remove } => self.tag(*block, add, remove),
            Op::SetReach { block, reach } => {
                self.may_edit(Record::Block(*block))?;
                let creator = self.caller.made(self.block(*block)?);
                let mut block = self.block_mut(*block)?;
                if creator && block.chosen.reach {
                    return Ok(());
                }
                block.reach = *reach;
                block.chosen.reach = !creator;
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

    /// `name`, or that with the first number that gives a name no other block
    /// has. What the block is called already stays if it is one of these. One
    /// that the caller can't see does not count, or the number would tell of it.
    fn name_apart(&self, key: BlockKey, name: &str) -> Result<String, Refusal> {
        let is_seen = |other| self.may(Verb::Observe, Record::Block(other)).is_ok();
        let is_free = |name: &str| {
            let name = name.to_ascii_lowercase();
            let mut called = self.model.blocks_called(&name);
            !called.any(|other| other != key && is_seen(other))
        };
        let held = self.block(key)?.name.as_deref();
        if let Some(held) = held.filter(|held| is_numbered(held, name) && is_free(held)) {
            return Ok(held.to_owned());
        }
        let numbered = (2_u32..).map(|n| format!("{name}-{n}"));
        let mut all = std::iter::once(name.to_owned()).chain(numbered);
        let free = all.find(|name| is_free(name));
        Ok(free.unwrap_or_else(|| name.to_owned()))
    }

    /// Add and take off tags. One that is already as asked is no change, so
    /// its revision stays. Taking off comes first, so a name in both stays.
    fn tag(
        &mut self,
        key: BlockKey,
        add: &BTreeSet<TagName>,
        remove: &BTreeSet<TagName>,
    ) -> Result<(), Refusal> {
        self.may_edit(Record::Block(key))?;
        let now = self.block(key)?.tags.clone();
        let mut tags = now.clone();
        tags.retain(|tag| !remove.contains(tag));
        tags.extend(add.iter().cloned());
        if tags.len() > MAX_TAGS {
            return Err(Refusal::Invalid("a block has at most 32 tags"));
        }
        if tags == now {
            return Ok(());
        }
        self.block_mut(key)?.tags = tags;
        Ok(())
    }

    /// Refuse unless the caller is the server or the block's own creator.
    pub(super) fn speaks_for(&self, block: &Block) -> Result<(), Refusal> {
        if self.caller.is_server() || self.caller.made(block) {
            return Ok(());
        }
        Err(Refusal::NotTheOwner)
    }

    fn set_acts_for(&mut self, key: BlockKey, acts_for: &Role) -> Result<(), Refusal> {
        let block = self.block(key)?;
        self.speaks_for(block)?;
        self.understood(&Record::Block(key))?;
        if block.external.is_none() {
            return Err(Refusal::Invalid(
                "only an announced block changes whom it acts for",
            ));
        }
        let acts_for = vouched(acts_for, &block.made_by.creator)?;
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
        let mut session = block.session;
        if let Some(parent) = bound_to {
            self.may(Verb::Organize, Record::Block(parent))?;
            self.not_closing(CloseTarget::Block(parent))?;
            let to = self.block(parent)?;
            if matches!(to.home, Home::Unmatched { .. }) {
                return Err(Refusal::Invalid(
                    "nothing can be bound to a block that waits to be matched",
                ));
            }
            session = to.session;
            if session != block.session {
                self.may(Verb::Organize, Record::Session(session))?;
                self.not_closing(CloseTarget::Session(session))?;
                if block.detached.is_none() {
                    return Err(Refusal::Bound {
                        block: key,
                        to: parent,
                    });
                }
                let moving = self.followers(&[key], false)?;
                self.go_to(session, &moving)?;
            }
        }
        let was_in = [
            block.bound_to,
            block.runs_in.and_then(|r| self.model.local(r)),
        ];
        // It can be drawn only in a block of its own session, and not in one
        // that is drawn in it.
        let can_show = |host: &BlockKey| {
            let near = self
                .model
                .block(*host)
                .is_some_and(|b| b.session == session);
            near && !self.model.chain(*host, shown_with).any(|b| b.key == key)
        };
        let runs_in_here = runs_in.and_then(|r| self.model.local(r)).filter(can_show);
        let is_in = runs_in_here.or_else(|| bound_to.filter(can_show));
        let follows = shown_with(&block).is_some_and(|host| was_in.contains(&Some(host)));
        let since = self.now;
        let mut block = self.block_mut(key)?;
        block.bound_to = bound_to;
        block.runs_in = runs_in;
        if follows && shown_with(&block) != is_in {
            let why = is_in.map_or(Why::NotPlaced, |block| Why::ShownWith { block });
            let why = why.into();
            block.detached = Some(Detached { why, since }.into());
        }
        Ok(())
    }
}

/// Whether `name` is `base`, or that with a number behind it.
fn is_numbered(name: &str, base: &str) -> bool {
    let is_base = |head: &str| head.eq_ignore_ascii_case(base);
    let is_number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
    is_base(name)
        || name
            .rsplit_once('-')
            .is_some_and(|(head, n)| is_base(head) && is_number(n))
}
