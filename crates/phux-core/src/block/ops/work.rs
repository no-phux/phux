//! [`Work`]: the copy a request is carried out on, and the small steps every
//! request is made of.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::answer::{Delta, Effect, Gone, Refusal, Reply};
use super::{Caller, Command, Given};
use crate::activation::Stamp;
use crate::actor::Verb;
use crate::block::ids::{BlockRef, HostKey};
use crate::block::layout::LayoutNode;
use crate::block::layout::Stack;
use crate::block::model::Model;
use crate::block::open::Kept;
use crate::block::record::{Block, Detached, Home, unknown_needs};
use crate::block::request::{Filled, Op};
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, Run};
use crate::block::session::{Session, Tab};
use crate::keys::{BlockKey, FreshKeys, OperationId, SessionKey, TabKey};

/// A request being carried out.
pub(super) struct Work<'a> {
    /// The model as it was.
    pub(super) before: &'a Model,
    /// The model as it will be. No step touches a revision or a session's
    /// view; [`Work::finish`] works them out.
    pub(super) model: Model,
    pub(super) operation: OperationId,
    pub(super) given: &'a Given<'a>,
    pub(super) caller: &'a Caller,
    pub(super) now: Stamp,
    pub(super) fresh: &'a mut dyn FreshKeys,
    /// The filled blocks not yet used.
    pub(super) filled: std::slice::Iter<'a, Filled>,
    pub(super) effects: Vec<Effect>,
    pub(super) reply: Reply,
    /// Why each removed block went.
    pub(super) gone: BTreeMap<BlockKey, Gone>,
    /// Runs another run replaced.
    pub(super) past: Vec<(BlockKey, Kept<Run>)>,
    /// Writes to what a store keeps beside a block.
    pub(super) beside: Vec<Delta>,
    /// Closes that landed.
    pub(super) landed: Vec<OperationId>,
}

impl<'a> Work<'a> {
    pub(super) fn new(
        before: &'a Model,
        command: &Command,
        given: &'a Given<'a>,
        caller: &'a Caller,
        now: Stamp,
        fresh: &'a mut dyn FreshKeys,
    ) -> Self {
        Self {
            before,
            model: before.without_receipts(),
            operation: command.operation,
            given,
            caller,
            now,
            fresh,
            filled: given.filled.iter(),
            effects: Vec::new(),
            reply: Reply::default(),
            gone: BTreeMap::new(),
            past: Vec::new(),
            beside: Vec::new(),
            landed: Vec::new(),
        }
    }

    pub(super) fn carry_out(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::SessionCreate { .. }
            | Op::SessionEnsure { .. }
            | Op::SessionRename { .. }
            | Op::SessionSetLifetime { .. }
            | Op::SessionSetProject { .. }
            | Op::SessionAccept { .. }
            | Op::SessionArrange { .. } => self.session_op(op),
            Op::TabOpen { .. }
            | Op::TabRename { .. }
            | Op::TabLock { .. }
            | Op::TabMove { .. }
            | Op::SetDivider { .. }
            | Op::SetFront { .. } => self.tab_op(op),
            Op::Open { block, at, on } => self.open(block, at, *on),
            Op::Place { block, at } => self.place(*block, at),
            Op::Swap { a, b } => self.swap(*a, *b),
            Op::BlockRename { .. }
            | Op::SetReach { .. }
            | Op::SetActsFor { .. }
            | Op::Rebind { .. }
            | Op::SetFacts { .. } => self.block_op(op),
            Op::Close { .. }
            | Op::UndoClose { .. }
            | Op::CloseExpired { .. }
            | Op::OwedSettled { .. } => self.close_op(op),
            Op::StopRun { .. }
            | Op::RunAgain { .. }
            | Op::RunStarted { .. }
            | Op::RunResumed { .. }
            | Op::RunEnded { .. }
            | Op::RunLost { .. }
            | Op::RunSaved { .. }
            | Op::Withdraw { .. } => self.run_op(op),
            Op::Undo { original } => self.undo(*original),
        }
    }

    // ---- who may do what ---------------------------------------------------

    /// Refuse unless the caller's grant allows this.
    pub(super) fn may(&self, verb: Verb, on: Record) -> Result<(), Refusal> {
        self.may_as(verb, on, None)
    }

    /// [`Self::may`] for a record that is involved because it is bound to
    /// `bound_to`.
    pub(super) fn may_as(
        &self,
        verb: Verb,
        on: Record,
        bound_to: Option<BlockKey>,
    ) -> Result<(), Refusal> {
        if (self.given.may)(verb, &on) {
            return Ok(());
        }
        Err(Refusal::Unauthorized { verb, on, bound_to })
    }

    /// Refuse unless the caller may change this record and this build knows
    /// everything the record needs. For a record the request itself is
    /// about; one that only has to follow another is not held to its needs.
    pub(super) fn may_edit(&self, record: Record) -> Result<(), Refusal> {
        self.understood(&record)?;
        self.may(Verb::Organize, record)
    }

    pub(super) fn understood(&self, record: &Record) -> Result<(), Refusal> {
        let needs = match record {
            Record::Session(key) => self.model.session(*key).map(|s| &s.needs),
            Record::Tab(key) => self.model.tab(*key).map(|t| &t.needs),
            Record::Block(key) => self.model.block(*key).map(|b| &b.needs),
            _ => None,
        };
        let need = needs.and_then(|needs| unknown_needs(needs).next());
        need.map_or(Ok(()), |need| {
            Err(Refusal::TooNew {
                record: record.clone(),
                need: need.to_owned(),
            })
        })
    }

    // ---- records -------------------------------------------------------------

    pub(super) fn session(&self, key: SessionKey) -> Result<&Session, Refusal> {
        let missing = Refusal::NotFound(Record::Session(key));
        self.model.session(key).ok_or(missing)
    }

    pub(super) fn session_mut(&mut self, key: SessionKey) -> Result<&mut Session, Refusal> {
        let missing = Refusal::NotFound(Record::Session(key));
        let session = self.model.sessions.get_mut(&key).ok_or(missing)?;
        Ok(Arc::make_mut(session))
    }

    pub(super) fn tab(&self, key: TabKey) -> Result<&Tab, Refusal> {
        let missing = Refusal::NotFound(Record::Tab(key));
        self.model.tab(key).ok_or(missing)
    }

    pub(super) fn tab_mut(&mut self, key: TabKey) -> Result<&mut Tab, Refusal> {
        let missing = Refusal::NotFound(Record::Tab(key));
        let tab = self.model.tabs.get_mut(&key).ok_or(missing)?;
        Ok(Arc::make_mut(tab))
    }

    pub(super) fn block(&self, key: BlockKey) -> Result<&Block, Refusal> {
        let missing = Refusal::NotFound(Record::Block(key));
        self.model.block(key).ok_or(missing)
    }

    pub(super) fn block_mut(&mut self, key: BlockKey) -> Result<&mut Block, Refusal> {
        let missing = Refusal::NotFound(Record::Block(key));
        let block = self.model.blocks.get_mut(&key).ok_or(missing)?;
        Ok(Arc::make_mut(block))
    }

    /// The tab a block is in.
    pub(super) fn tab_with(&self, key: BlockKey) -> Result<TabKey, Refusal> {
        self.block(key)?;
        let tab = self.model.tab_of(key).ok_or(Refusal::NoPlace(key))?;
        Ok(tab.key)
    }

    /// A block as a reference that names the host it runs on.
    pub(super) const fn reference(&self, block: &Block) -> BlockRef {
        BlockRef {
            host: self.host_of(&block.home),
            block: block.key,
        }
    }

    const fn host_of(&self, home: &Home) -> HostKey {
        match home {
            Home::On(host) => *host,
            Home::Here | Home::Unmatched { .. } => self.before.host,
        }
    }

    /// Sixteen bytes no session, tab or block has.
    pub(super) fn fresh_key(&mut self) -> Result<[u8; 16], Refusal> {
        let bytes = self.fresh.fresh();
        let taken = self.model.session(SessionKey::from_bytes(bytes)).is_some()
            || self.model.tab(TabKey::from_bytes(bytes)).is_some()
            || self.model.block(BlockKey::from_bytes(bytes)).is_some();
        if taken {
            return Err(Refusal::Invalid("a fresh key was used before"));
        }
        Ok(bytes)
    }

    // ---- closing -------------------------------------------------------------

    /// Refuse if a close already covers `target`: nothing new may join what
    /// an old timer will sweep away.
    pub(super) fn not_closing(&self, target: CloseTarget) -> Result<(), Refusal> {
        let covers = |by: CloseTarget| match target {
            CloseTarget::Block(key) => self.model.covers(by, key),
            CloseTarget::Session(_) => by == target,
            CloseTarget::Tab(key) => {
                let session = self.model.tab(key).map(|tab| tab.session);
                by == target || session.is_some_and(|key| by == CloseTarget::Session(key))
            }
        };
        let close = self.model.closes().find(|close| covers(close.target));
        close.map_or(Ok(()), |close| Err(Refusal::Closing(close.close)))
    }

    // ---- places --------------------------------------------------------------

    /// Take a block out of the tab that holds it, if one does. A tab left
    /// empty goes.
    pub(super) fn take_out(&mut self, key: BlockKey) -> Result<(), Refusal> {
        let Some(tab) = self.model.tab_of(key) else {
            return Ok(());
        };
        let (tab, left) = (tab.key, tab.layout.without(key)?);
        match left {
            Some(layout) => self.tab_mut(tab)?.layout = layout,
            None => self.drop_tab(tab)?,
        }
        Ok(())
    }

    fn drop_tab(&mut self, key: TabKey) -> Result<(), Refusal> {
        let session = self.tab(key)?.session;
        self.session_mut(session)?.tabs.retain(|tab| *tab != key);
        self.model.tabs.remove(&key);
        Ok(())
    }

    /// Put a tab into a session's order, at the end if `index` is absent or
    /// past it.
    pub(super) fn order_tab(
        &mut self,
        session: SessionKey,
        tab: TabKey,
        index: Option<u16>,
    ) -> Result<(), Refusal> {
        let tabs = &mut self.session_mut(session)?.tabs;
        let at = index.map_or(tabs.len(), |at| usize::from(at).min(tabs.len()));
        tabs.insert(at, tab);
        Ok(())
    }

    /// Make a tab.
    pub(super) fn make_tab(
        &mut self,
        session: SessionKey,
        index: Option<u16>,
        name: Option<String>,
        layout: LayoutNode<Stack>,
    ) -> Result<TabKey, Refusal> {
        let key = TabKey::from_bytes(self.fresh_key()?);
        let tab = Tab {
            key,
            session,
            name,
            locked: false,
            layout,
            needs: std::collections::BTreeSet::new(),
            revision: crate::keys::Revision::FIRST,
            extra: crate::block::Extra::new(),
        };
        self.model.tabs.insert(key, Arc::new(tab));
        self.order_tab(session, key, index)?;
        self.reply.tabs.push(key);
        Ok(key)
    }

    /// Mark a block as in no tab.
    pub(super) fn detach(&mut self, key: BlockKey, detached: Detached) -> Result<(), Refusal> {
        self.block_mut(key)?.detached = Some(detached.into());
        Ok(())
    }

    /// Remove a block's record and its spot. Remembers its last run for the
    /// day its creator brings it back.
    pub(super) fn drop_block(&mut self, key: BlockKey, why: Gone) -> Result<(), Refusal> {
        self.take_out(key)?;
        let missing = Refusal::NotFound(Record::Block(key));
        let block = self.model.blocks.remove(&key).ok_or(missing)?;
        if let Some(external) = self.external_mut(&block) {
            external.last_run = block.run.as_ref().map(|run| run.id).max(external.last_run);
            external.last_revision = Some(block.revision);
        }
        self.gone.insert(key, why);
        Ok(())
    }

    /// The record of the creator's own id for a block of this host.
    pub(super) fn external_mut(&mut self, block: &Block) -> Option<&mut crate::block::External> {
        if block.home != Home::Here {
            return None;
        }
        let name = (block.made_by.creator.clone(), block.external.clone()?);
        self.model.externals.get_mut(&name).map(Arc::make_mut)
    }
}
