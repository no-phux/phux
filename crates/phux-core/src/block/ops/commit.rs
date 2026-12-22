//! From a carried-out request to what is committed, and into the model once
//! it is.

use std::collections::BTreeSet;
use std::sync::Arc;

use serde::Serialize;

use super::answer::{Applied, Delta, Receipt, Refusal, Transition};
use super::rows::changes;
use super::work::Work;
use super::{Undo, is_report};
use crate::activation::SessionLifetime;
use crate::block::map::Map;
use crate::block::model::{Model, shown_with};
use crate::block::record::{Block, Detached, OnEnd, Why};
use crate::block::request::Op;
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, RunState};
use crate::block::session::{Session, Tab};
use crate::block::stored::write_row;
use crate::keys::{BlockKey, Revision, SessionKey, TabKey};

impl Work<'_> {
    /// Hold the result to every check and work out what changed.
    pub(super) fn finish(mut self, op: &Op) -> Result<Applied, Refusal> {
        self.settle();
        self.settle_revisions();
        if !overrides_locks(op) {
            let tabs = self.tabs_losing_blocks();
            let checked = self.check_locks(&tabs);
            #[cfg(debug_assertions)]
            self.assert_no_other_lock(&checked);
            checked?;
        }
        let broken = self.model.check_touched(self.before, &self.touched);
        #[cfg(debug_assertions)]
        self.model.assert_checked(&broken);
        if let Some(broken) = broken.into_iter().next() {
            return Err(self.overtaken(op, Refusal::Breaks(broken)));
        }
        self.raise_views();
        self.reply.revision = self.revision_named(op);
        let events = self.events();
        let receipt = (!is_report(op)).then(|| self.receipt(op)).transpose()?;
        Ok(Applied {
            operation: self.operation,
            transition: Transition {
                deltas: self.deltas()?,
                events,
                receipt,
            },
            effects: self.effects,
            reply: self.reply,
            replayed: false,
        })
    }

    /// The first answer, to keep. A tab nested almost to the limit leaves no
    /// room for a copy of itself inside a receipt; that change is carried out
    /// and can't be undone.
    fn receipt(&self, op: &Op) -> Result<Receipt, Refusal> {
        let mut receipt = Receipt {
            operation: self.operation,
            actor: self.caller.actor.clone(),
            block: self.caller.block,
            op: op.clone(),
            at: self.now,
            reply: self.reply.clone(),
            undo: Undo::of(op, self.before, &self.model, &self.touched),
        };
        let record = Record::Receipt(receipt.operation);
        if receipt.undo.is_some() && writable(&record, &receipt).is_err() {
            receipt.undo = None;
        }
        writable(&record, &receipt)?;
        Ok(receipt)
    }

    /// What must follow from any change: nothing is shown with a block that
    /// left, no ephemeral session outlives its last block, and no close
    /// waits for something gone.
    ///
    /// Only for what was sound before. What the request itself asked for
    /// wrongly is left for the check to refuse.
    fn settle(&mut self) {
        let mut stranded = BTreeSet::new();
        for block in &self.touched.blocks {
            stranded.extend(self.model.guests_of(*block).chain([*block]));
        }
        stranded.retain(|key| self.model.block(*key).is_some_and(|b| self.is_stranded(b)));
        for key in stranded {
            let (why, since) = (Why::NotPlaced.into(), self.now);
            if let Ok(mut block) = self.block_mut(key) {
                block.detached = Some(Detached { why, since }.into());
            }
        }
        for key in self.sessions_of_touched_blocks() {
            self.end_if_empty(key);
        }
        for key in self.touched.sessions.clone() {
            self.end_if_empty(key);
        }
        let (sessions, tabs, blocks) = (
            &self.touched.sessions,
            &self.touched.tabs,
            &self.touched.blocks,
        );
        let gone = sessions.iter().copied().map(CloseTarget::Session);
        let gone = gone.chain(tabs.iter().copied().map(CloseTarget::Tab));
        let gone = gone.chain(blocks.iter().copied().map(CloseTarget::Block));
        let gone = gone.filter(|target| !self.model.has(*target));
        let pointless: Vec<_> = gone
            .flat_map(|target| self.model.closes_of(target))
            .collect();
        for close in pointless {
            self.drop_close(close);
        }
    }

    /// Every session a touched block was or is in.
    fn sessions_of_touched_blocks(&self) -> BTreeSet<SessionKey> {
        let blocks = self.touched.blocks.iter();
        let was = blocks.clone().filter_map(|key| self.before.block(*key));
        let is = blocks.filter_map(|key| self.model.block(*key));
        was.chain(is).map(|block| block.session).collect()
    }

    /// An ephemeral session ends with the last block that keeps it. One this
    /// request made empty is left for the check.
    fn end_if_empty(&mut self, key: SessionKey) {
        let ends = self
            .model
            .session(key)
            .is_some_and(|session| session.lifetime == SessionLifetime::Ephemeral);
        let known = self.before.session(key).is_some();
        if ends && known && key != self.model.intake && !self.model.is_kept(key) {
            self.drop_session(key);
        }
    }

    /// Whether the block it is shown with left it behind, in this request.
    fn is_stranded(&self, block: &Block) -> bool {
        let Some(host) = shown_with(block) else {
            return false;
        };
        let was = self.before.block(block.key);
        was.is_some_and(|was| was.detached == block.detached)
            && self
                .model
                .block(host)
                .is_none_or(|host| host.session != block.session)
    }

    /// Every tab that may have lost a block that was staying, or its unlocked
    /// state: touched ones, those of touched blocks, and those a new close
    /// reaches.
    fn tabs_losing_blocks(&self) -> BTreeSet<TabKey> {
        let mut tabs = self.touched.tabs.clone();
        let mut blocks = self.touched.blocks.clone();
        for close in &self.touched.closes {
            match self.model.closes.get(close).map(|close| close.target) {
                Some(CloseTarget::Block(key)) => blocks.extend(self.model.with_bound(key)),
                Some(CloseTarget::Tab(key)) => {
                    tabs.insert(key);
                    let held = self.model.tab(key).into_iter().flat_map(Tab::blocks);
                    blocks.extend(held.flat_map(|block| self.model.with_bound(block)));
                }
                Some(CloseTarget::Session(key)) => tabs.extend(self.model.tabs_of(key)),
                None => {}
            }
        }
        for block in blocks {
            tabs.extend(self.model.tabs_with(block));
        }
        tabs
    }

    /// A locked tab keeps at least one block that is staying.
    fn check_locks(&self, tabs: &BTreeSet<TabKey>) -> Result<(), Refusal> {
        for key in tabs {
            let (was, is) = (self.before.tab(*key), self.model.tab(*key));
            let left = is.map(|tab| staying(&self.model, tab));
            let Some(was) = was.filter(|tab| tab.locked) else {
                if left == Some(0) && is.is_some_and(|tab| tab.locked) {
                    return Err(Refusal::NothingToLock(*key));
                }
                continue;
            };
            // A tab with nothing staying already is not what this emptied,
            // unless it takes the tab itself.
            let emptied = left.is_none_or(|left| left == 0 && staying(self.before, was) > 0);
            if emptied {
                return Err(Refusal::TabLocked(*key));
            }
        }
        Ok(())
    }

    /// Looking at every tab must find what looking at a few did.
    #[cfg(debug_assertions)]
    fn assert_no_other_lock(&self, found: &Result<(), Refusal>) {
        crate::block::map::uncounted(|| {
            let all = self.before.tabs().chain(self.model.tabs());
            let all = all.map(|tab| tab.key).collect();
            assert_eq!(self.check_locks(&all).is_ok(), found.is_ok());
        });
    }

    /// Raise the view of every session a reader would now see differently.
    fn raise_views(&mut self) {
        let mut seen = BTreeSet::new();
        for (was, is) in changes(
            &self.touched.sessions,
            &self.before.sessions,
            &self.model.sessions,
        ) {
            seen.extend(was.or(is).map(|session| session.key));
        }
        for (was, is) in changes(&self.touched.tabs, &self.before.tabs, &self.model.tabs) {
            seen.extend(was.into_iter().chain(is).map(|tab| tab.session));
        }
        for (was, is) in changes(
            &self.touched.blocks,
            &self.before.blocks,
            &self.model.blocks,
        ) {
            seen.extend(was.into_iter().chain(is).map(|block| block.session));
        }
        for (was, is) in changes(
            &self.touched.closes,
            &self.before.closes,
            &self.model.closes,
        ) {
            let target = was.or(is).map(|close| close.target);
            seen.extend(target.and_then(|target| self.session_of(target)));
        }
        for key in seen {
            if let Ok(mut session) = self.session_mut(key) {
                session.view = session.view.saturating_add(1);
            }
        }
    }

    fn session_of(&self, target: CloseTarget) -> Option<SessionKey> {
        let find = |model: &Model| match target {
            CloseTarget::Session(key) => Some(key),
            CloseTarget::Tab(key) => model.tab(key).map(|tab| tab.session),
            CloseTarget::Block(key) => model.block(key).map(|block| block.session),
        };
        find(&self.model).or_else(|| find(self.before))
    }

    /// The new revision of the one record a request is about.
    fn revision_named(&self, op: &Op) -> Option<Revision> {
        let (session, tab, block) = subject(op);
        let block = block.or_else(|| self.reply.blocks.first().map(|opened| opened.block));
        let session = session.or(self.reply.session);
        if let Some(key) = tab {
            return self.model.tab(key).map(|tab| tab.revision);
        }
        if let Some(key) = session {
            return self.model.session(key).map(|session| session.revision);
        }
        self.model.block(block?).map(|block| block.revision)
    }

    /// Every record write, removals first: a name or a number one record
    /// gives up may be another's by the end.
    fn deltas(&self) -> Result<Vec<Delta>, Refusal> {
        let (before, after, touched) = (self.before, &self.model, &self.touched);
        let (mut drops, mut puts) = (Vec::new(), Vec::new());
        for (was, is) in changes(&touched.sessions, &before.sessions, &after.sessions) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Session(row.key), &**row)?;
                    puts.push(Delta::PutSession(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropSession(row.key))),
            }
        }
        for (was, is) in changes(&touched.tabs, &before.tabs, &after.tabs) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Tab(row.key), &**row)?;
                    puts.push(Delta::PutTab(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropTab(row.key))),
            }
        }
        for (was, is) in changes(&touched.blocks, &before.blocks, &after.blocks) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Block(row.key), &**row)?;
                    puts.push(Delta::PutBlock(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropBlock(row.key))),
            }
        }
        for (was, is) in changes(&touched.closes, &before.closes, &after.closes) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Close(row.close), &**row)?;
                    puts.push(Delta::PutClose(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropClose(row.close))),
            }
        }
        for (was, is) in changes(&touched.owed, &before.owed, &after.owed) {
            match (was, is) {
                (_, Some(row)) => puts.push(Delta::PutOwed(Arc::clone(row))),
                (was, None) => {
                    drops.extend(was.map(|row| Delta::DropOwed(row.host, row.block)));
                }
            }
        }
        for (was, is) in changes(&touched.stops, &before.stops, &after.stops) {
            match (was, is) {
                (_, Some(row)) => {
                    let (block, run) = (row.block, row.run.id);
                    writable(&Record::Stop { block, run }, &**row)?;
                    puts.push(Delta::PutStop(Arc::clone(row)));
                }
                (was, None) => {
                    drops.extend(was.map(|row| Delta::DropStop(row.block, row.run.id)));
                }
            }
        }
        for (_, is) in changes(&touched.externals, &before.externals, &after.externals) {
            if let Some(row) = is {
                let record = Record::External {
                    creator: row.creator.clone(),
                    id: row.id.clone(),
                };
                writable(&record, &**row)?;
                puts.push(Delta::PutExternal(Arc::clone(row)));
            }
        }
        puts.extend(self.beside.iter().cloned());
        let past = self.past.iter().cloned();
        puts.extend(past.map(|(block, run)| Delta::PastRun(block, run)));
        if before.next_alias != after.next_alias {
            puts.push(Delta::NextAlias(after.next_alias));
        }
        drops.append(&mut puts);
        Ok(drops)
    }
}

/// Requests a lock does not stop: closing the whole session, a close that
/// was allowed when it was asked, and things that already happened.
fn overrides_locks(op: &Op) -> bool {
    let session = matches!(
        op,
        Op::Close {
            target: CloseTarget::Session(_),
            ..
        }
    );
    session || is_report(op)
}

/// How many of a tab's blocks are neither closing nor on their way out.
fn staying(model: &Model, tab: &Tab) -> usize {
    let stays = |key: &BlockKey| {
        let leaving = model.block(*key).is_none_or(|block| {
            let state = block.run.as_ref().map(|run| run.state);
            state == Some(RunState::Stopping) && block.on_end == OnEnd::Remove
        });
        !leaving && !model.is_closing(*key)
    };
    tab.blocks().filter(stays).count()
}

/// The session, tab or block a request is about.
const fn subject(op: &Op) -> (Option<SessionKey>, Option<TabKey>, Option<BlockKey>) {
    match op {
        Op::SessionRename { session, .. }
        | Op::SessionSetLifetime { session, .. }
        | Op::SessionSetProject { session, .. }
        | Op::SessionAccept { session, .. }
        | Op::SessionArrange { session, .. } => (Some(*session), None, None),
        Op::TabRename { tab, .. } | Op::TabLock { tab, .. } | Op::TabMove { tab, .. } => {
            (None, Some(*tab), None)
        }
        Op::Place { block, .. }
        | Op::BlockRename { block, .. }
        | Op::SetReach { block, .. }
        | Op::SetActsFor { block, .. }
        | Op::Rebind { block, .. }
        | Op::SetFacts { block, .. }
        | Op::StopRun { block, .. }
        | Op::RunAgain { block, .. }
        | Op::RunStarted { block, .. }
        | Op::RunResumed { block, .. }
        | Op::RunEnded { block, .. }
        | Op::RunLost { block, .. }
        | Op::RunSaved { block, .. } => (None, None, Some(*block)),
        _ => (None, None, None),
    }
}

fn writable<T: Serialize>(record: &Record, row: &T) -> Result<(), Refusal> {
    write_row(row).map(drop).map_err(|why| Refusal::Unwritable {
        record: record.clone(),
        why: why.to_string(),
    })
}

trait Versioned: Clone + PartialEq {
    fn revision(&mut self) -> &mut Revision;
}

macro_rules! versioned {
    ($($row:ty)*) => {$(
        impl Versioned for $row {
            fn revision(&mut self) -> &mut Revision {
                &mut self.revision
            }
        }
    )*};
}

versioned! { Session Tab Block }

impl Work<'_> {
    /// One step for each row that changed, none for one that came out the
    /// same.
    fn settle_revisions(&mut self) {
        let before = self.before;
        let sessions = stepped(
            &self.touched.sessions,
            &before.sessions,
            &self.model.sessions,
        );
        let tabs = stepped(&self.touched.tabs, &before.tabs, &self.model.tabs);
        let blocks = stepped(&self.touched.blocks, &before.blocks, &self.model.blocks);
        for row in sessions {
            self.model.put_session(row);
        }
        for row in tabs {
            self.model.put_tab(row);
        }
        for row in blocks {
            self.model.put_block(row);
        }
    }
}

/// Every row that changed, one revision on.
fn stepped<K: Ord, V: Versioned>(
    touched: &BTreeSet<K>,
    before: &Map<K, Arc<V>>,
    after: &Map<K, Arc<V>>,
) -> Vec<Arc<V>> {
    let rows = changes(touched, before, after).filter_map(|(was, is)| was.and(is));
    let mut rows: Vec<_> = rows.cloned().collect();
    for row in &mut rows {
        let revision = Arc::make_mut(row).revision();
        *revision = revision.next();
    }
    rows
}

impl Model {
    /// Take over what was committed. `transition` must come from [`super::apply`]
    /// on this very model, with nothing committed in between.
    pub fn commit(&mut self, transition: &Transition) {
        for delta in &transition.deltas {
            self.write(delta);
        }
        if let Some(receipt) = &transition.receipt {
            self.put_receipt(Arc::new(receipt.clone()));
        }
    }

    fn write(&mut self, delta: &Delta) {
        match delta {
            Delta::PutSession(row) => {
                self.put_session(Arc::clone(row));
            }
            Delta::DropSession(key) => {
                self.drop_session(key);
            }
            Delta::PutTab(row) => {
                self.put_tab(Arc::clone(row));
            }
            Delta::DropTab(key) => {
                self.drop_tab(key);
            }
            Delta::PutBlock(row) => {
                self.put_block(Arc::clone(row));
            }
            Delta::DropBlock(key) => {
                self.drop_block(key);
            }
            Delta::PutClose(row) => {
                self.put_close(Arc::clone(row));
            }
            Delta::DropClose(key) => {
                self.drop_close(key);
            }
            Delta::PutOwed(row) => {
                self.put_owed(Arc::clone(row));
            }
            Delta::DropOwed(host, block) => {
                self.drop_owed(&(*host, *block));
            }
            Delta::PutExternal(row) => {
                self.put_external(row);
            }
            Delta::PutStop(row) => {
                self.put_stop(Arc::clone(row));
            }
            Delta::DropStop(block, run) => {
                self.drop_stop(&(*block, *run));
            }
            Delta::PutReceipt(row) => {
                self.put_receipt(Arc::clone(row));
            }
            // Only the store keeps these.
            Delta::PutOptions(..)
            | Delta::PutSaved(..)
            | Delta::DropSaved(..)
            | Delta::DropTombstone(..)
            | Delta::PastRun(..) => {}
            Delta::NextAlias(next) => self.next_alias = *next,
        }
    }
}
