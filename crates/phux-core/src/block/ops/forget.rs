//! Taking a name back: a block that is no longer shared leaves no trace of
//! what it was called.

use std::sync::Arc;

use super::answer::{Delta, Receipt};
use super::work::Work;
use crate::block::open::{Kept, Open};
use crate::block::party::{ActsFor, Attribution, Party, Role};
use crate::block::request::{NewBlock, NewTab, Op};
use crate::keys::BlockKey;

impl Work<'_> {
    /// Remove a block's name from every receipt and undo, and from what other
    /// records remember it by.
    pub(super) fn forget_name(&mut self, key: BlockKey) {
        for receipt in self.before.receipts.values() {
            let mut changed = (**receipt).clone();
            changed.forget_name(key);
            if changed != **receipt {
                self.beside.push(Delta::PutReceipt(Arc::new(changed)));
            }
        }
        let blocks = self.model.blocks();
        let remember = blocks.filter(|block| {
            let acts_for = match &block.acts_for {
                Open::Known(ActsFor::One(who)) => remembers(who, key),
                _ => false,
            };
            acts_for || remembers(&block.started_by, key)
        });
        let remember: Vec<_> = remember.map(|block| block.key).collect();
        for block in remember {
            if let Some(block) = self.model.blocks.get_mut(&block) {
                let block = Arc::make_mut(block);
                forget_label(&mut block.started_by, key);
                if let Open::Known(ActsFor::One(who)) = &mut block.acts_for {
                    forget_label(who, key);
                }
            }
        }
        for close in self.model.closes.values_mut() {
            if remembers(&close.by, key) {
                forget_label(&mut Arc::make_mut(close).by, key);
            }
        }
    }
}

fn remembers(who: &Kept<Attribution>, key: BlockKey) -> bool {
    let party = who.party.known();
    who.label.is_some() && matches!(party, Some(Party::Block(block)) if block.block == key)
}

fn forget_label(who: &mut Kept<Attribution>, key: BlockKey) {
    if remembers(who, key) {
        who.label = None;
    }
}

impl Receipt {
    /// Take a block's name out of what was asked and out of the undo. The
    /// same request sent again is then no longer the one this answers.
    fn forget_name(&mut self, key: BlockKey) {
        let mut opened = self.reply.blocks.iter().map(|opened| opened.block);
        let mut forget = |new: &mut NewBlock| {
            if opened.next() == Some(key) {
                new.name = None;
            }
            if let Some(Role::One(who)) = &mut new.acts_for
                && matches!(&who.party, Party::Block(block) if block.block == key)
            {
                who.label = None;
            }
        };
        let mut in_tab = |tab: &mut NewTab| {
            tab.layout
                .each_leaf(&mut |stack| stack.blocks.iter_mut().for_each(&mut forget));
        };
        match &mut self.op {
            Op::Open { block, .. } => {
                let (name, blocks) = (&mut block.name, &self.reply.blocks);
                if blocks.iter().any(|opened| opened.block == key) {
                    *name = None;
                }
            }
            Op::TabOpen { tab, .. } => in_tab(tab),
            Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
                tabs.iter_mut().for_each(in_tab);
            }
            Op::BlockRename { block, name } if *block == key => *name = None,
            _ => {}
        }
        if let Some(undo) = &mut self.undo {
            undo.forget_name(key);
        }
    }
}
