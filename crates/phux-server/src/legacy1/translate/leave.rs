//! Layouts, locks, and what leaves a session.
//!
//! In 1.x a child is a record like any other. It stays when its parent is
//! removed, and may be listed in another session. In the model it goes where
//! its parent goes, so before a parent goes for good its children are freed.

use std::collections::BTreeSet;

use phux_core::block::{
    ArrangedTab, BlockKey, CloseTarget, Facts, OnEnd, Op, Outcome, PlaceAt, RunId, RunState, Tab,
    TabKey,
};
use phux_core::{Delta, ResourceKey, SessionKey};

use super::super::Off;
use super::super::take::{Layout, block_key, why};
use super::Work;

impl Work<'_> {
    pub(super) fn layout(&self, session: SessionKey) -> Layout {
        self.read.layout(session)
    }

    /// Give a session the layout 1.x has.
    pub(super) fn arrange(&mut self, session: SessionKey) -> Result<(), Off> {
        if self.model.session(session).is_none() {
            // It shows something from elsewhere now.
            if !self.read.holds(session) {
                return Ok(());
            }
            self.make_empty(session)?;
        }
        let layout = self.layout(session);
        if !self.loosen(session)? {
            self.loosen_leaving(&layout.tabs)?;
        }
        let seen = self.tabs(session);
        let seen = seen.iter().map(|tab| (tab.key, tab.revision)).collect();
        let tabs = layout.tabs.iter().map(|tab| ArrangedTab {
            key: tab.key,
            name: tab.name.clone(),
            layout: tab.layout.clone(),
        });
        let op = Op::SessionArrange {
            session,
            seen,
            tabs: tabs.collect(),
            remote: layout.remote.into_iter().map(|entry| entry.0).collect(),
        };
        self.ask(op)?;
        self.settle_locks(&layout.tabs)?;
        self.settle(session)
    }

    fn tabs(&self, session: SessionKey) -> Vec<Tab> {
        let row = self.model.session(session);
        let keys = row.map_or(&[][..], |row| &row.tabs).iter();
        keys.filter_map(|key| self.model.tab(*key).cloned())
            .collect()
    }

    pub(super) fn lock(&mut self, tab: TabKey, locked: bool) -> Result<(), Off> {
        self.ask(Op::TabLock { tab, locked })
    }

    /// Unlock the tabs of a session where 1.x shows something the model has no
    /// place for, such as a pane that is in another tab first. To 1.x that
    /// keeps a locked tab, and the model can't see it. 1.x has judged its own
    /// locks already.
    ///
    /// Whether any was: [`Self::settle_locks`] locks them again.
    fn loosen(&mut self, session: SessionKey) -> Result<bool, Off> {
        let tabs = self.tabs(session).into_iter().filter(|tab| tab.locked);
        let locked: Vec<_> = tabs.map(|tab| tab.key).collect();
        if locked.is_empty() || !self.layout(session).left_out {
            return Ok(false);
        }
        for tab in locked {
            self.lock(tab, false)?;
        }
        Ok(true)
    }

    /// Unlock each tab whose new layout has only panes on their way out. 1.x
    /// lets a layout leave those in a locked tab when what it drops was bound
    /// to one of them, as it goes too. The model has that staying.
    fn loosen_leaving(&mut self, tabs: &[Tab]) -> Result<(), Off> {
        for tab in tabs {
            let locked = self.model.tab(tab.key).is_some_and(|is| is.locked);
            if locked && tab.blocks().all(|block| self.leaving(block)) {
                self.lock(tab.key, false)?;
            }
        }
        Ok(())
    }

    /// Whether a block goes once its run has stopped, with no close to wait
    /// for: a tab of closing ones can't be locked again.
    fn leaving(&self, key: BlockKey) -> bool {
        let block = self.model.block(key);
        let stopping = block
            .filter(|block| block.on_end == OnEnd::Remove)
            .and_then(|block| block.run.as_ref())
            .is_some_and(|run| run.state == RunState::Stopping);
        stopping && !self.model.is_closing(key)
    }

    /// Lock what 1.x has locked, and nothing else.
    fn settle_locks(&mut self, tabs: &[Tab]) -> Result<(), Off> {
        for tab in tabs {
            let is = self.model.tab(tab.key).map(|is| is.locked);
            if is.is_some_and(|is| is != tab.locked) {
                self.lock(tab.key, tab.locked)?;
            }
        }
        Ok(())
    }

    pub(super) fn stop(&mut self, block: BlockKey, run: RunId, force: bool) -> Result<(), Off> {
        let session = self.model.tab_of(block).map(|tab| tab.session);
        let loose = match session {
            Some(session) if self.loosen(session)? => Some(session),
            _ => None,
        };
        self.ask(Op::StopRun { block, run, force })?;
        loose.map_or(Ok(()), |session| {
            self.settle_locks(&self.layout(session).tabs)
        })
    }

    /// Take a block off screen, if it is on one.
    fn detach(&mut self, block: BlockKey) -> Result<(), Off> {
        let session = self.model.tab_of(block).map(|tab| tab.session);
        session.map_or(Ok(()), |session| self.put(block, session))
    }

    /// Put a block, and what is bound to it, in a session and no tab.
    fn put(&mut self, block: BlockKey, session: SessionKey) -> Result<(), Off> {
        let old = ResourceKey::from_bytes(*block.as_bytes());
        let Some(old) = self.read.org.resource(&old) else {
            return Ok(());
        };
        if self.model.session(session).is_none() {
            self.make_empty(session)?;
        }
        let why = why(old.kind);
        self.ask(Op::Place {
            block,
            at: PlaceAt::Detached { session, why },
        })
    }

    /// Move the resources this request moved. Each leaves its tab: placing it
    /// is another request, or the rest of this one. Returns the sessions they
    /// went to.
    pub(super) fn moved(&mut self) -> Result<BTreeSet<SessionKey>, Off> {
        let deltas = self.step.transition.deltas.iter();
        let moved: Vec<_> = deltas
            .filter_map(|delta| match delta {
                Delta::PutResource(row) => Some(row.key),
                _ => None,
            })
            .collect();
        let from = moved
            .iter()
            .filter_map(|key| self.model.block(block_key(*key)));
        let from: BTreeSet<_> = from.map(|block| block.session).collect();
        let mut loose = Vec::new();
        for session in from {
            if self.loosen(session)? {
                loose.push(session);
            }
        }
        for key in &moved {
            self.detach(block_key(*key))?;
        }
        let mut joined = BTreeSet::new();
        for key in moved {
            let Some(old) = self.read.org.resource(&key) else {
                continue;
            };
            let (block, to) = (block_key(key), self.read.session_of(old));
            let is = self.model.block(block);
            // A child went with its parent, or stays with it.
            let stays = is.is_none_or(|is| is.bound_to.is_some() || is.session == to);
            if stays {
                continue;
            }
            for along in self.model.with_bound(block) {
                self.detach(along)?;
            }
            self.put(block, to)?;
            self.settle(to)?;
            joined.insert(to);
        }
        for session in loose {
            self.settle_locks(&self.layout(session).tabs)?;
        }
        Ok(joined)
    }

    /// Undo from what 1.x kept for it: the model has no receipts.
    pub(super) fn undone(&mut self) -> Result<(), Off> {
        // A child listed there may have waited for its parent, in a layout
        // that 1.x had no need to change.
        let mut joined = self.moved()?;
        let deltas = self.step.transition.deltas.clone();
        for delta in &deltas {
            match delta {
                Delta::PutSession(row) => {
                    let is = self.model.session(row.key);
                    let Some(is) = is.filter(|is| is.awaiting != row.awaiting_organization) else {
                        continue;
                    };
                    let (session, expected) = (row.key, is.revision);
                    self.ask(if row.awaiting_organization {
                        Op::SessionAwait { session }
                    } else {
                        Op::SessionAccept { session, expected }
                    })?;
                }
                Delta::PutArrangement(row) => {
                    if let phux_core::ArrangementOwner::Session(session) = row.owner {
                        // It puts the locks back with the layout.
                        for tab in self.tabs(session) {
                            if tab.locked {
                                self.lock(tab.key, false)?;
                            }
                        }
                        joined.insert(session);
                    }
                }
                _ => {}
            }
        }
        self.arrange_all(joined)
    }

    /// Untie what is bound to a block that goes and that 1.x keeps. It is
    /// where 1.x lists it from then on. Returns the sessions it went to:
    /// their layouts may have it already, and had no use for it.
    fn free_children(&mut self, parent: BlockKey) -> Result<BTreeSet<SessionKey>, Off> {
        let mut joined = BTreeSet::new();
        for child in self.model.with_bound(parent) {
            let key = ResourceKey::from_bytes(*child.as_bytes());
            let old = self.read.org.resource(&key).filter(|_| child != parent);
            let (Some(old), Some(is)) = (old, self.model.block(child)) else {
                continue;
            };
            let (from, runs_in, to) = (is.session, is.runs_in, self.read.session_of(old));
            let facts: Facts = self.read.facts(old);
            self.ask(Op::SetFacts {
                block: child,
                facts,
            })?;
            self.ask(Op::Rebind {
                block: child,
                bound_to: None,
                runs_in,
            })?;
            if from != to {
                self.put(child, to)?;
                joined.insert(to);
            }
        }
        Ok(joined)
    }

    /// A run ended and took its record along.
    pub(super) fn ended_and_gone(&mut self, key: ResourceKey) -> Result<(), Off> {
        let block = block_key(key);
        let joined = self.free_children(block)?;
        let phux_core::Op::ActivationEnded {
            activation,
            state,
            outcome,
            diagnostic,
            ..
        } = self.step.op
        else {
            return Ok(());
        };
        let mut run =
            phux_core::Activation::starting(*activation, self.read.org.instance(), self.step.now);
        (run.state, run.outcome, run.diagnostic) = (*state, Some(*outcome), *diagnostic);
        self.ask(Op::RunEnded {
            block,
            run: super::run_id(*activation),
            outcome: super::outcome(&run).unwrap_or(Outcome::Unobserved),
            why: None,
        })?;
        self.arrange_all(joined)
    }

    fn arrange_all(&mut self, sessions: BTreeSet<SessionKey>) -> Result<(), Off> {
        sessions
            .into_iter()
            .try_for_each(|session| self.arrange(session))
    }

    pub(super) fn removed(&mut self, key: ResourceKey) -> Result<(), Off> {
        let joined = self.free_children(block_key(key))?;
        self.remove(block_key(key))?;
        self.arrange_all(joined)
    }

    fn remove(&mut self, block: BlockKey) -> Result<(), Off> {
        let Some(tab) = self.model.tab_of(block) else {
            return self.close(CloseTarget::Block(block), true);
        };
        // The server itself may empty a locked tab, or leave in it only what
        // is stopping. Whoever else asked was refused by 1.x.
        let (tab, session, locked) = (tab.key, tab.session, tab.locked);
        if locked {
            self.lock(tab, false)?;
        }
        self.close(CloseTarget::Block(block), true)?;
        if locked {
            self.settle_locks(&self.layout(session).tabs)?;
        }
        Ok(())
    }

    pub(super) fn killed(&mut self, session: SessionKey) -> Result<(), Off> {
        let deltas = self.step.transition.deltas.iter();
        let removed: Vec<_> = deltas
            .filter_map(|delta| match delta {
                Delta::RemoveResource(key) => Some(block_key(*key)),
                _ => None,
            })
            .collect();
        let mut joined = BTreeSet::new();
        for block in &removed {
            joined.extend(self.free_children(*block)?);
        }
        if self.model.session(session).is_some() {
            self.close(CloseTarget::Session(session), false)?;
        }
        // A child of a pane elsewhere was listed here.
        for block in removed {
            if self.model.block(block).is_some() {
                self.close(CloseTarget::Block(block), false)?;
            }
        }
        // 1.x ends these programs itself, and never says how they ended.
        let stops: Vec<_> = self.model.stops().map(|s| (s.block, s.run.id)).collect();
        for (block, run) in stops {
            self.ask(Op::RunEnded {
                block,
                run,
                outcome: Outcome::Unobserved,
                why: None,
            })?;
        }
        self.arrange_all(joined)
    }

    fn close(&mut self, target: CloseTarget, only_if_empty: bool) -> Result<(), Off> {
        self.ask(Op::Close {
            target,
            undo_for_ms: 0,
            only_if_empty,
            force: false,
        })
    }

    /// Close the sessions 1.x deleted that the model still has: it counts
    /// what a session shows from elsewhere, and 1.x does not.
    pub(super) fn end_sessions(&mut self) -> Result<(), Off> {
        let deltas = self.step.transition.deltas.iter();
        let deleted: Vec<_> = deltas
            .filter_map(|delta| match delta {
                Delta::DeleteSession(key) => Some(*key),
                _ => None,
            })
            .collect();
        for session in deleted {
            if self.model.session(session).is_some() {
                self.close(CloseTarget::Session(session), true)?;
            }
        }
        Ok(())
    }
}
