//! From a carried-out request to what is committed, and into the model once
//! it is.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde::Serialize;

use super::answer::{Applied, Delta, Receipt, Refusal, Transition};
use super::work::Work;
use super::{Undo, is_report};
use crate::activation::SessionLifetime;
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
        let before = self.before;
        settle_revisions(&before.sessions, &mut self.model.sessions);
        settle_revisions(&before.tabs, &mut self.model.tabs);
        settle_revisions(&before.blocks, &mut self.model.blocks);
        if !overrides_locks(op) {
            self.check_locks()?;
        }
        if let Some(broken) = self.model.check().into_iter().next() {
            return Err(Self::overtaken(op, Refusal::Breaks(broken)));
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
            undo: Undo::of(op, self.before, &self.model),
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
        let blocks = self.model.blocks();
        let stranded = blocks.filter(|block| self.is_stranded(block));
        let stranded: Vec<_> = stranded.map(|block| block.key).collect();
        for key in stranded {
            let detached = Detached {
                why: Why::NotPlaced.into(),
                since: self.now,
            };
            if let Some(block) = self.model.blocks.get_mut(&key) {
                Arc::make_mut(block).detached = Some(detached.into());
            }
        }
        let unbound = self.model.blocks().filter(|block| block.bound_to.is_none());
        let kept: BTreeSet<_> = unbound.map(|block| block.session).collect();
        let (before, intake) = (self.before, self.model.intake);
        self.model.sessions.retain(|key, session| {
            session.lifetime == SessionLifetime::Persistent
                || kept.contains(key)
                || *key == intake
                || before.session(*key).is_none()
        });
        let (sessions, tabs, blocks) = (&self.model.sessions, &self.model.tabs, &self.model.blocks);
        self.model.closes.retain(|_, close| match close.target {
            CloseTarget::Session(key) => sessions.contains_key(&key),
            CloseTarget::Tab(key) => tabs.contains_key(&key),
            CloseTarget::Block(key) => blocks.contains_key(&key),
        });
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

    /// A locked tab keeps at least one block that is staying.
    fn check_locks(&self) -> Result<(), Refusal> {
        for tab in self.model.tabs().filter(|tab| tab.locked) {
            let was = self.before.tab(tab.key).is_some_and(|tab| tab.locked);
            if !was && staying(&self.model, tab) == 0 {
                return Err(Refusal::NothingToLock(tab.key));
            }
        }
        for tab in self.before.tabs().filter(|tab| tab.locked) {
            let left = self.model.tab(tab.key);
            let left = left.map_or(0, |tab| staying(&self.model, tab));
            // A tab with nothing staying already is not what this emptied,
            // unless it takes the tab itself.
            let gone = self.model.tab(tab.key).is_none();
            let emptied = gone || (left == 0 && staying(self.before, tab) > 0);
            if emptied {
                return Err(Refusal::TabLocked(tab.key));
            }
        }
        Ok(())
    }

    /// Raise the view of every session a reader would now see differently.
    fn raise_views(&mut self) {
        let mut seen = BTreeSet::new();
        for (was, is) in changes(&self.before.sessions, &self.model.sessions) {
            seen.extend(was.or(is).map(|session| session.key));
        }
        for (was, is) in changes(&self.before.tabs, &self.model.tabs) {
            seen.extend(was.into_iter().chain(is).map(|tab| tab.session));
        }
        for (was, is) in changes(&self.before.blocks, &self.model.blocks) {
            seen.extend(was.into_iter().chain(is).map(|block| block.session));
        }
        for (was, is) in changes(&self.before.closes, &self.model.closes) {
            let target = was.or(is).map(|close| close.target);
            seen.extend(target.and_then(|target| self.session_of(target)));
        }
        for key in seen {
            if let Some(session) = self.model.sessions.get_mut(&key) {
                let session = Arc::make_mut(session);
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
        let (before, after) = (self.before, &self.model);
        let (mut drops, mut puts) = (Vec::new(), Vec::new());
        for (was, is) in changes(&before.sessions, &after.sessions) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Session(row.key), &**row)?;
                    puts.push(Delta::PutSession(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropSession(row.key))),
            }
        }
        for (was, is) in changes(&before.tabs, &after.tabs) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Tab(row.key), &**row)?;
                    puts.push(Delta::PutTab(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropTab(row.key))),
            }
        }
        for (was, is) in changes(&before.blocks, &after.blocks) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Block(row.key), &**row)?;
                    puts.push(Delta::PutBlock(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropBlock(row.key))),
            }
        }
        for (was, is) in changes(&before.closes, &after.closes) {
            match (was, is) {
                (_, Some(row)) => {
                    writable(&Record::Close(row.close), &**row)?;
                    puts.push(Delta::PutClose(Arc::clone(row)));
                }
                (was, None) => drops.extend(was.map(|row| Delta::DropClose(row.close))),
            }
        }
        for (was, is) in changes(&before.owed, &after.owed) {
            match (was, is) {
                (_, Some(row)) => puts.push(Delta::PutOwed(Arc::clone(row))),
                (was, None) => {
                    drops.extend(was.map(|row| Delta::DropOwed(row.host, row.block)));
                }
            }
        }
        for (was, is) in changes(&before.stops, &after.stops) {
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
        for (_, is) in changes(&before.externals, &after.externals) {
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

pub(super) type Change<'a, V> = (Option<&'a Arc<V>>, Option<&'a Arc<V>>);

/// Every row that differs, as it was and as it is.
pub(super) fn changes<'a, K: Ord, V>(
    before: &'a BTreeMap<K, Arc<V>>,
    after: &'a BTreeMap<K, Arc<V>>,
) -> impl Iterator<Item = Change<'a, V>> {
    let dropped = before.iter().filter(|(key, _)| !after.contains_key(key));
    let put = after.iter().filter_map(|(key, row)| {
        let was = before.get(key);
        let same = was.is_some_and(|was| Arc::ptr_eq(was, row));
        (!same).then_some((was, Some(row)))
    });
    dropped.map(|(_, row)| (Some(row), None)).chain(put)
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

/// One step for each row that changed, none for one that came out the same.
fn settle_revisions<K: Ord, V: Versioned>(
    before: &BTreeMap<K, Arc<V>>,
    after: &mut BTreeMap<K, Arc<V>>,
) {
    for (key, row) in after {
        let Some(was) = before.get(key).filter(|was| !Arc::ptr_eq(was, row)) else {
            continue;
        };
        if **was == **row {
            *row = Arc::clone(was);
            continue;
        }
        let revision = Arc::make_mut(row).revision();
        *revision = revision.next();
    }
}

impl Model {
    /// Take over what was committed. `transition` must come from [`super::apply`]
    /// on this very model, with nothing committed in between.
    pub fn commit(&mut self, transition: &Transition) {
        for delta in &transition.deltas {
            self.write(delta);
        }
        if let Some(receipt) = &transition.receipt {
            let receipt = Arc::new(receipt.clone());
            self.receipts.insert(receipt.operation, receipt);
        }
    }

    fn write(&mut self, delta: &Delta) {
        match delta {
            Delta::PutSession(row) => {
                self.sessions.insert(row.key, Arc::clone(row));
            }
            Delta::DropSession(key) => {
                self.sessions.remove(key);
            }
            Delta::PutTab(row) => {
                self.tabs.insert(row.key, Arc::clone(row));
            }
            Delta::DropTab(key) => {
                self.tabs.remove(key);
            }
            Delta::PutBlock(row) => {
                self.blocks.insert(row.key, Arc::clone(row));
            }
            Delta::DropBlock(key) => {
                self.blocks.remove(key);
            }
            Delta::PutClose(row) => {
                self.closes.insert(row.close, Arc::clone(row));
            }
            Delta::DropClose(key) => {
                self.closes.remove(key);
            }
            Delta::PutOwed(row) => {
                self.owed.insert((row.host, row.block), Arc::clone(row));
            }
            Delta::DropOwed(host, block) => {
                self.owed.remove(&(*host, *block));
            }
            Delta::PutExternal(row) => {
                let name = (row.creator.clone(), row.id.clone());
                self.externals.insert(name, Arc::clone(row));
            }
            Delta::PutStop(row) => {
                self.stops.insert((row.block, row.run.id), Arc::clone(row));
            }
            Delta::DropStop(block, run) => {
                self.stops.remove(&(*block, *run));
            }
            Delta::PutReceipt(row) => {
                self.receipts.insert(row.operation, Arc::clone(row));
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

    /// A copy to work on. Rows are shared until one changes. Receipts stay
    /// behind: there may be thousands, and no request reads another's.
    pub(super) fn without_receipts(&self) -> Self {
        Self {
            host: self.host,
            intake: self.intake,
            next_alias: self.next_alias,
            sessions: self.sessions.clone(),
            tabs: self.tabs.clone(),
            blocks: self.blocks.clone(),
            closes: self.closes.clone(),
            owed: self.owed.clone(),
            stops: self.stops.clone(),
            externals: self.externals.clone(),
            receipts: BTreeMap::new(),
        }
    }
}
