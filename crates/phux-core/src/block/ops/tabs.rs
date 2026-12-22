//! Requests about a tab and its layout.

use super::answer::Refusal;
use super::work::Work;
use crate::actor::Verb;
use crate::block::layout::Stack;
use crate::block::request::{NewStack, NewTab, Op};
use crate::block::rule::Record;
use crate::block::run::CloseTarget;
use crate::keys::{SessionKey, TabKey};

impl Work<'_> {
    pub(super) fn tab_op(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::TabOpen {
                session,
                index,
                tab,
            } => {
                let record = Record::Session(*session);
                self.session(*session)?;
                self.may(Verb::Create, record.clone())?;
                self.understood(&record)?;
                self.not_closing(CloseTarget::Session(*session))?;
                self.open_tab(*session, *index, tab)?;
                self.reply.made = true;
                Ok(())
            }
            Op::TabRename { tab, name } => {
                self.may_edit(Record::Tab(*tab))?;
                self.tab_mut(*tab)?.name.clone_from(name);
                Ok(())
            }
            Op::TabLock { tab, locked } => {
                self.may_edit(Record::Tab(*tab))?;
                if *locked {
                    self.not_closing(CloseTarget::Tab(*tab))?;
                }
                self.tab_mut(*tab)?.locked = *locked;
                Ok(())
            }
            Op::TabMove { tab, to, index } => self.move_tab(*tab, *to, *index),
            Op::SetDivider {
                between: (a, b),
                share,
            } => {
                let tab = self.tab_with(*a)?;
                self.may_edit(Record::Tab(tab))?;
                Ok(self.tab_mut(tab)?.layout.set_divider(*a, *b, *share)?)
            }
            Op::SetFront { block } => {
                let tab = self.tab_with(*block)?;
                self.may_edit(Record::Tab(tab))?;
                Ok(self.tab_mut(tab)?.layout.set_front(*block)?)
            }
            _ => Ok(()),
        }
    }

    /// Make a tab and everything in it.
    pub(super) fn open_tab(
        &mut self,
        session: SessionKey,
        index: Option<u16>,
        new: &NewTab,
    ) -> Result<(), Refusal> {
        let mut refused = None;
        let layout = new.layout.filter_map(&mut |stack| {
            if refused.is_some() {
                return None;
            }
            match self.open_stack(session, stack) {
                Ok(stack) => Some(stack),
                Err(why) => {
                    refused = Some(why);
                    None
                }
            }
        });
        if let Some(why) = refused {
            return Err(why);
        }
        let layout = layout.ok_or(Refusal::Invalid("a tab is never empty"))?;
        let tab = self.make_tab(session, index, new.name.clone(), layout)?;
        self.tab_mut(tab)?.locked = new.locked;
        Ok(())
    }

    fn open_stack(&mut self, session: SessionKey, new: &NewStack) -> Result<Stack, Refusal> {
        let mut blocks = Vec::with_capacity(new.blocks.len());
        for block in &new.blocks {
            blocks.push(self.make_block(block, session, None)?);
        }
        Stack::new(blocks, new.front).map_err(|why| Refusal::Layout(why.into()))
    }

    fn move_tab(&mut self, key: TabKey, to: SessionKey, index: u16) -> Result<(), Refusal> {
        let from = self.tab(key)?.session;
        self.session(to)?;
        self.may_edit(Record::Tab(key))?;
        self.may_edit(Record::Session(from))?;
        self.may_edit(Record::Session(to))?;
        self.not_closing(CloseTarget::Tab(key))?;
        self.not_closing(CloseTarget::Session(to))?;
        self.session_mut(from)?.tabs.retain(|tab| *tab != key);
        self.order_tab(to, key, Some(index))?;
        if from == to {
            return Ok(());
        }
        let blocks: Vec<_> = self.tab(key)?.blocks().collect();
        self.tab_mut(key)?.session = to;
        let moving = self.followers(&blocks, true)?;
        self.go_to(to, &moving)
    }
}
