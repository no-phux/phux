//! Forgetting: the name of a block that is no longer shared, and ids nobody
//! can miss.

use std::collections::BTreeSet;
use std::sync::Arc;

use super::answer::{Delta, Receipt};
use super::undo::Undo;
use super::work::Work;
use crate::block::index::mentioned;
use crate::block::model::{External, FORGET_IDS_AFTER_MS};
use crate::block::open::{Kept, Open};
use crate::block::party::{ActsFor, Attribution, Party, Reach, Role};
use crate::block::request::{NewBlock, NewTab, Op};
use crate::keys::BlockKey;

impl Work<'_> {
    /// Forget ids whose block left long ago and that nothing can ask about.
    /// One that says what must not happen is kept: opened again unasked, shown
    /// to more people, or started twice as the same run.
    pub(super) fn forget_ids(&mut self, at_most: u32) {
        let long_ago = self.now.as_millis().checked_sub(FORGET_IDS_AFTER_MS);
        let forgettable = |id: &External| {
            let left = id
                .left
                .is_some_and(|left| Some(left.as_millis()) <= long_ago);
            let block = id.block;
            left && id.closed.is_none()
                && !id.unshared
                && !id.given
                && id.reach != Some(Reach::OwnerOnly)
                && self.model.block(block).is_none()
                && self.model.stops_of(block).next().is_none()
                && self.model.receipts_naming(block).next().is_none()
        };
        let ids = self.model.externals.values().filter(|id| forgettable(id));
        let ids = ids.map(|id| (id.left, id.creator.clone(), id.id.clone()));
        let mut ids: Vec<_> = ids.collect();
        ids.sort_unstable();
        ids.truncate(usize::try_from(at_most).unwrap_or(usize::MAX));
        for (_, creator, id) in ids {
            self.drop_external((creator, id));
        }
    }

    /// Remove a block's name from every receipt and undo, and from what other
    /// records remember it by.
    pub(super) fn forget_name(&mut self, key: BlockKey) {
        let receipts = self.before.receipts_naming(key);
        for receipt in receipts.filter_map(|id| self.before.receipt(id)) {
            let mut changed = receipt.clone();
            changed.forget_name(key);
            if changed != *receipt {
                self.beside.push(Delta::PutReceipt(Arc::new(changed)));
            }
        }
        let blocks: Vec<_> = self.model.blocks_naming(key).collect();
        for block in blocks {
            if let Ok(mut block) = self.block_mut(block) {
                forget_label(&mut block.started_by, key);
                if let Open::Known(ActsFor::One(who)) = &mut block.acts_for {
                    forget_label(who, key);
                }
            }
        }
        let closes: Vec<_> = self.model.closes_by(key).collect();
        for close in closes {
            if let Some(mut close) = self.close_mut(close) {
                forget_label(&mut close.by, key);
            }
        }
    }
}

fn forget_label(who: &mut Kept<Attribution>, key: BlockKey) {
    if mentioned(who) == Some(key) {
        who.label = None;
    }
}

/// The blocks a request asks to make.
fn new_blocks(op: &Op) -> Vec<&NewBlock> {
    match op {
        Op::Open { block, .. } => vec![block],
        Op::TabOpen { tab, .. } => {
            let stacks = tab.layout.leaves().into_iter();
            stacks.flat_map(|stack| &stack.blocks).collect()
        }
        Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
            let stacks = tabs.iter().flat_map(|tab| tab.layout.leaves());
            stacks.flat_map(|stack| &stack.blocks).collect()
        }
        _ => Vec::new(),
    }
}

/// Every place where a request says whose work something does.
fn roles(op: &Op) -> Vec<&Role> {
    let set = match op {
        Op::SetActsFor { acts_for, .. } => Some(acts_for),
        _ => None,
    };
    let new = new_blocks(op).into_iter();
    new.filter_map(|new| new.acts_for.as_ref())
        .chain(set)
        .collect()
}

const fn block_in(role: &Role) -> Option<BlockKey> {
    match role {
        Role::One(who) => match &who.party {
            Party::Block(block) => Some(block.block),
            _ => None,
        },
        _ => None,
    }
}

fn forget_in(role: &mut Role, key: BlockKey) {
    if block_in(role) == Some(key)
        && let Role::One(who) = role
    {
        who.label = None;
    }
}

impl Receipt {
    /// Every block whose name this may hold: those it opened, renamed or
    /// named a party by, and those its undo would name.
    pub(in crate::block) fn names_blocks(&self) -> BTreeSet<BlockKey> {
        let mut all: BTreeSet<_> = self.undo.iter().flat_map(Undo::names_blocks).collect();
        if let Op::BlockRename { block, .. } = &self.op {
            all.insert(*block);
        }
        all.extend(self.reply.blocks.iter().map(|opened| opened.block));
        all.extend(roles(&self.op).into_iter().filter_map(block_in));
        all
    }

    /// Take a block's name out of what was asked and out of the undo. The
    /// same request sent again is then no longer the one this answers.
    fn forget_name(&mut self, key: BlockKey) {
        let mut opened = self.reply.blocks.iter().map(|opened| opened.block);
        let mut forget = |new: &mut NewBlock| {
            if opened.next() == Some(key) {
                new.name = None;
            }
            if let Some(role) = &mut new.acts_for {
                forget_in(role, key);
            }
        };
        let mut in_tab = |tab: &mut NewTab| {
            tab.layout
                .each_leaf(&mut |stack| stack.blocks.iter_mut().for_each(&mut forget));
        };
        match &mut self.op {
            Op::Open { block, .. } => forget(block),
            Op::SetActsFor { acts_for, .. } => forget_in(acts_for, key),
            Op::TabOpen { tab, .. } => in_tab(tab),
            Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
                tabs.iter_mut().for_each(in_tab);
            }
            Op::BlockRename { block, name, apart } if *block == key => {
                *name = None;
                if let Some(apart) = apart {
                    apart.had = None;
                }
            }
            _ => {}
        }
        if let Some(undo) = &mut self.undo {
            undo.forget_name(key);
        }
    }
}
