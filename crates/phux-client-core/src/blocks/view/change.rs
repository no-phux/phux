//! Taking an [`Update`] into a [`SessionView`].

use std::collections::BTreeSet;

use super::{
    Ask, At, Before, Block, BlockKey, BlockRead, Change, CloseTarget, Left, Live, MOST_LEFT, Notes,
    OperationId, PendingClose, Session, SessionView, Step, Tab, TabKey, Update, popup, shown_with,
};

/// What a record was before an update, to put it back.
enum Was {
    Session(Box<Session>),
    Tab(TabKey, Option<Box<Tab>>),
    Block(BlockKey, Option<Box<BlockRead>>),
    Close(OperationId, Option<Box<PendingClose>>),
    Left(Vec<Left>),
}

impl SessionView {
    pub(super) fn take_in(&mut self, update: Update, notes: &mut Notes) -> Step {
        if update.server != self.server {
            return Step::ReadAgain;
        }
        let (number, new) = match update.at {
            At::View(new) => (self.view, new),
            At::Live(new) => (self.live, new),
        };
        if new <= number {
            return Step::Old;
        }
        if new - number > 1 {
            return Step::ReadAgain;
        }
        if update.changes.contains(&Change::SessionGone) {
            return Step::Gone;
        }
        let mut before = Vec::with_capacity(update.changes.len());
        for change in update.changes {
            if !self.change(change, &mut before) {
                self.put_back(before);
                return Step::ReadAgain;
            }
        }
        if !self.holds_together(&before) {
            self.put_back(before);
            return Step::ReadAgain;
        }
        match update.at {
            At::View(new) => (self.view, self.session.view) = (new, new),
            At::Live(new) => self.live = new,
        }
        self.note(&before, notes);
        Step::Done
    }

    /// Note what an update brought, from what it touched.
    fn note(&self, was: &[Was], notes: &mut Notes) {
        let mut before = Before {
            left: &self.left,
            ..Before::default()
        };
        // The first is how it was before all of it.
        for was in was.iter().rev() {
            match was {
                Was::Block(key, old) => {
                    before.blocks.insert(*key, old.as_deref());
                }
                Was::Close(_, Some(old)) => before.closes.push((old.close, old.target)),
                Was::Left(old) => before.left = old,
                _ => {}
            }
        }
        notes.compare(&before, self, false);
    }

    /// Make one change. False when it is about something that is not here.
    fn change(&mut self, change: Change, before: &mut Vec<Was>) -> bool {
        match change {
            Change::Session(new) => {
                let same = new.key == self.session.key;
                let old = std::mem::replace(&mut self.session, *new);
                before.push(Was::Session(Box::new(old)));
                same
            }
            Change::Tab(tab) => {
                let (key, ours) = (tab.key, tab.session == self.session.key);
                before.push(Was::Tab(key, self.set_tab(key, Some(*tab)).map(Box::new)));
                ours
            }
            Change::TabGone(key) => {
                before.push(Was::Tab(key, self.set_tab(key, None).map(Box::new)));
                true
            }
            Change::Block(block) => {
                self.change_block(*block, before);
                true
            }
            Change::BlockGone(key) => {
                let old = self.set_block(key, None);
                before.push(Was::Block(key, old.map(Box::new)));
                true
            }
            Change::Left(left) => {
                before.push(Was::Left(self.left.clone()));
                match self.left.iter_mut().find(|old| old.is_same(&left)) {
                    Some(old) => *old = *left,
                    None => self.left.push(*left),
                }
                let extra = self.left.len().saturating_sub(MOST_LEFT);
                self.left.drain(..extra);
                true
            }
            Change::Finished(key, at) => self.now(key, before, |live| live.finished = Some(at)),
            Change::Unseen(key, unseen) => self.now(key, before, |live| live.unseen = unseen),
            Change::Closing(close) => {
                let key = close.close;
                let old = self.set_close(key, Some(*close));
                before.push(Was::Close(key, old.map(Box::new)));
                true
            }
            Change::ClosingOver(key) => {
                let old = self.set_close(key, None);
                before.push(Was::Close(key, old.map(Box::new)));
                true
            }
            Change::Status(key, status) => self.now(key, before, |live| live.status = status),
            Change::Size(key, size) => self.now(key, before, |live| live.size = size),
            Change::Lease(key, lease) => self.now(key, before, |live| live.lease = lease),
            Change::Typed(key, typed) => self.now(key, before, |live| live.typed = Some(typed)),
            Change::Down(key, down) => self.now(key, before, |live| live.down = down),
            Change::Ask(key, ask) => self.now(key, before, |live| live.ask(*ask)),
            Change::AskOver(key, id) => {
                self.now(key, before, |live| live.asks.retain(|ask| ask.id != id))
            }
            // The first is handled before any change is made.
            Change::SessionGone | Change::Unknown => false,
        }
    }

    fn change_block(&mut self, block: Block, before: &mut Vec<Was>) {
        let key = block.key;
        let old = self.set_block(key, None);
        let live = old
            .as_ref()
            .map_or_else(Live::default, |old| old.live.clone());
        self.set_block(key, Some(BlockRead { block, live }));
        before.push(Was::Block(key, old.map(Box::new)));
    }

    fn now(
        &mut self,
        key: BlockKey,
        before: &mut Vec<Was>,
        change: impl FnOnce(&mut Live),
    ) -> bool {
        let Some(row) = self.blocks.get_mut(&key) else {
            return false;
        };
        before.push(Was::Block(key, Some(Box::new(row.clone()))));
        change(&mut row.live);
        true
    }

    fn put_back(&mut self, before: Vec<Was>) {
        for was in before.into_iter().rev() {
            match was {
                Was::Session(old) => self.session = *old,
                Was::Left(old) => self.left = old,
                Was::Tab(key, old) => drop(self.set_tab(key, old.map(|old| *old))),
                Was::Close(key, old) => drop(self.set_close(key, old.map(|old| *old))),
                Was::Block(key, old) => drop(self.set_block(key, old.map(|old| *old))),
            }
        }
    }

    /// Whether everything an update touched is in one place. If not, part of
    /// it was lost on the way.
    fn holds_together(&self, touched: &[Was]) -> bool {
        let (mut blocks, mut order) = (BTreeSet::new(), false);
        for was in touched {
            match was {
                Was::Session(old) => order |= old.tabs != self.session.tabs,
                Was::Tab(key, old) => {
                    let new = self.tab(*key);
                    order |= old.is_some() != new.is_some();
                    let old = old.iter().flat_map(|tab| tab.blocks());
                    blocks.extend(old.chain(new.into_iter().flat_map(Tab::blocks)));
                }
                Was::Block(key, _) => drop(blocks.insert(*key)),
                Was::Close(..) | Was::Left(_) => {}
            }
        }
        (!order || self.order_is_whole()) && blocks.into_iter().all(|key| self.is_in_one_place(key))
    }

    fn order_is_whole(&self) -> bool {
        let order: BTreeSet<_> = self.session.tabs.iter().collect();
        order.len() == self.session.tabs.len() && order.into_iter().eq(self.tabs.keys())
    }

    /// Whether a block is in one tab or says that it is in none. One without
    /// a record may be one this client is not shown.
    fn is_in_one_place(&self, key: BlockKey) -> bool {
        let tabs = self.tabs_with(key).count();
        self.block(key).is_none_or(|block| {
            block.session == self.session.key && tabs + usize::from(block.detached.is_some()) == 1
        })
    }

    /// Put a block in place of the one with its key, and return that.
    pub(super) fn set_block(&mut self, key: BlockKey, new: Option<BlockRead>) -> Option<BlockRead> {
        let guest = |row: &BlockRead| Some((shown_with(&row.block)?, key));
        let old = self.blocks.remove(&key);
        let floats = |row: &BlockRead| Some((popup(&row.block)?, key));
        if let Some(entry) = old.as_ref().and_then(guest) {
            self.guests.remove(&entry);
        }
        if let Some(entry) = old.as_ref().and_then(floats) {
            self.popups.remove(&entry);
        }
        if let Some(new) = new {
            self.guests.extend(guest(&new));
            self.popups.extend(floats(&new));
            self.blocks.insert(key, new);
        }
        old
    }

    /// Put a tab in place of the one with its key, and return that.
    pub(super) fn set_tab(&mut self, key: TabKey, new: Option<Tab>) -> Option<Tab> {
        let old = self.tabs.remove(&key);
        for block in old.iter().flat_map(Tab::blocks) {
            self.spots.remove(&(block, key));
        }
        if let Some(new) = new {
            self.spots.extend(new.blocks().map(|block| (block, key)));
            self.tabs.insert(key, new);
        }
        old
    }

    /// Put a close in place of the one with its key, and return that.
    pub(super) fn set_close(
        &mut self,
        key: OperationId,
        new: Option<PendingClose>,
    ) -> Option<PendingClose> {
        let entry = |close: &PendingClose| -> (CloseTarget, OperationId) { (close.target, key) };
        let old = self.closes.remove(&key);
        if let Some(old) = &old {
            self.targets.remove(&entry(old));
        }
        if let Some(new) = new {
            self.targets.insert(entry(&new));
            self.closes.insert(key, new);
        }
        old
    }
}

impl Live {
    /// Add a question, or replace the one with its id where it stands.
    fn ask(&mut self, ask: Ask) {
        match self.asks.iter_mut().find(|old| old.id == ask.id) {
            Some(old) => *old = ask,
            None => self.asks.push(ask),
        }
    }
}
