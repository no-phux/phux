//! Closing: planned whole, undoable for a while, then landed whole.

use std::collections::BTreeSet;

use super::answer::{Closing, Effect, Gone, Refusal};
use super::work::Work;
use crate::activation::Stamp;
use crate::actor::Verb;
use crate::block::check::is_ephemeral;
use crate::block::open::Extra;
use crate::block::record::{Block, Home};
use crate::block::request::Op;
use crate::block::rule::Record;
use crate::block::run::{CloseTarget, Owed, PendingClose};
use crate::keys::{BlockKey, OperationId};

impl Work<'_> {
    pub(super) fn close_op(&mut self, op: &Op) -> Result<(), Refusal> {
        match op {
            Op::Close {
                target,
                undo_for_ms,
                only_if_empty,
                force,
            } => self.close(*target, *undo_for_ms, *only_if_empty, *force),
            Op::UndoClose { close } => self.undo_close(*close),
            Op::CloseExpired { close } => {
                let missing = Refusal::NotFound(Record::Close(*close));
                let close = self.drop_close(*close).ok_or(missing)?;
                if self.now < close.until {
                    return Err(Refusal::TooEarly(close.until));
                }
                self.landed.push(close.close);
                self.land(close.target, close.force, close.close)
            }
            Op::OwedSettled { host, block, close } => {
                let (host, block) = (*host, *block);
                let owed = self.model.owed.get(&(host, block));
                if owed.is_none_or(|owed| owed.close != *close) {
                    return Err(Refusal::NotFound(Record::Owed { host, block }));
                }
                self.drop_owed((host, block));
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn close(
        &mut self,
        target: CloseTarget,
        undo_for_ms: u32,
        only_if_empty: bool,
        force: bool,
    ) -> Result<(), Refusal> {
        let blocks = self.closed_by(target)?;
        self.may_close(target, &blocks)?;
        if only_if_empty {
            let mut ending = blocks.iter().filter_map(|key| self.model.block(*key));
            let running =
                ending.find(|block| !only_unshown(block, target) && may_be_running(block));
            if let Some(block) = running {
                return Err(Refusal::StillRunning(block.key));
            }
        }
        // An ephemeral session ends with its last process, so the close that
        // empties one is not held for undo.
        if undo_for_ms == 0 || self.empties_ephemeral(&blocks) {
            self.landed.push(self.operation);
            return self.land(target, force, self.operation);
        }
        let same = self.model.closes_of(target).next();
        if let Some(same) = same {
            // Closing already. Asking again does not make it take longer to
            // undo; asking harder counts.
            if let Some(mut same) = self.close_mut(same) {
                same.force |= force;
            }
            self.reply.closing = self.model.closes.get(&same).map(|same| closing(same));
            return Ok(());
        }
        let close = PendingClose {
            close: self.operation,
            by: self.caller.attribution().into(),
            target,
            asked: self.now,
            until: Stamp(self.now.0.saturating_add(u64::from(undo_for_ms))),
            force,
            extra: Extra::new(),
        };
        self.reply.closing = Some(closing(&close));
        self.write(close);
        Ok(())
    }

    /// [`Model::closed_by`], for what is there and may be closed.
    fn closed_by(&self, target: CloseTarget) -> Result<Vec<BlockKey>, Refusal> {
        match target {
            CloseTarget::Block(key) => drop(self.block(key)?),
            CloseTarget::Tab(key) => drop(self.tab(key)?),
            CloseTarget::Session(key) if key == self.model.intake => {
                return Err(Refusal::Intake);
            }
            CloseTarget::Session(key) => drop(self.session(key)?),
        }
        Ok(self.model.closed_by(target))
    }

    /// Whether taking `blocks` leaves an ephemeral session they are in with
    /// nothing that keeps it.
    fn empties_ephemeral(&self, blocks: &[BlockKey]) -> bool {
        let gone: BTreeSet<_> = blocks.iter().collect();
        let sessions: BTreeSet<_> = blocks
            .iter()
            .filter_map(|key| self.model.block(*key))
            .map(|block| block.session)
            .collect();
        sessions.into_iter().any(|key| {
            let mut members = self.model.members_of(key);
            self.model.session(key).is_some_and(is_ephemeral)
                && members.all(|(bound, block)| bound || gone.contains(&block))
        })
    }

    /// Refuse unless the caller may end all of it.
    fn may_close(&self, target: CloseTarget, blocks: &[BlockKey]) -> Result<(), Refusal> {
        match target {
            CloseTarget::Block(_) => {}
            CloseTarget::Tab(key) => self.may(Verb::Terminate, Record::Tab(key))?,
            CloseTarget::Session(key) => self.may(Verb::Terminate, Record::Session(key))?,
        }
        let all: BTreeSet<_> = blocks.iter().collect();
        for key in blocks {
            let verb = if only_unshown(self.block(*key)?, target) {
                Verb::Organize
            } else {
                Verb::Terminate
            };
            let to = self.block(*key)?.bound_to;
            let to = to.filter(|to| target != CloseTarget::Block(*key) && all.contains(to));
            self.may_as(verb, Record::Block(*key), to)?;
        }
        Ok(())
    }

    /// Take away everything `target` covers now.
    ///
    /// Nothing can have joined it since it was asked: that is refused while
    /// a close is pending.
    fn land(
        &mut self,
        target: CloseTarget,
        force: bool,
        asked: OperationId,
    ) -> Result<(), Refusal> {
        let closes: Vec<_> = self.model.closes_of(target).collect();
        for close in closes {
            self.drop_close(close);
            self.landed.push(close);
        }
        let blocks = self.closed_by(target)?;
        if let CloseTarget::Session(key) = target {
            // The order goes with the session, so no tab is taken out of it.
            let tabs: Vec<_> = self.model.tabs_of(key).collect();
            for tab in tabs {
                self.drop_tab_row(tab);
            }
        }
        self.take_out_all(&blocks)?;
        for key in blocks {
            let block = self.block(key)?.clone();
            if only_unshown(&block, target) {
                self.drop_block(key, Gone::Unshown)?;
                continue;
            }
            let bound_to = block.bound_to.filter(|_| target != CloseTarget::Block(key));
            self.end(&block, bound_to, force, asked);
            // What is only bound to something closed may come back: closing
            // one place it ran must not stop it resuming in another.
            let named = target == CloseTarget::Block(key) || block.bound_to.is_none();
            let now = self.now;
            if let Some(mut external) = self.external_mut(&block).filter(|_| named) {
                external.closed = Some(now);
            }
            self.drop_block(key, Gone::Closed)?;
        }
        if let CloseTarget::Session(key) = target {
            self.drop_session(key);
        }
        Ok(())
    }

    /// Have a block's run ended: here by its creator, elsewhere by its host,
    /// which is owed the close until it says it heard.
    pub(super) fn end(
        &mut self,
        block: &Block,
        bound_to: Option<BlockKey>,
        force: bool,
        close: OperationId,
    ) {
        let Home::On(host) = block.home else {
            self.stop_for_good(block, bound_to, force, close);
            return;
        };
        let block = block.key;
        let owed = Owed {
            host,
            block,
            close,
            since: self.now,
            force,
            extra: Extra::new(),
        };
        self.write(owed);
        self.effects.push(Effect::Tell {
            host,
            block,
            close,
            force,
        });
    }

    /// Undo a close: the named one, or the newest the caller may undo.
    fn undo_close(&mut self, close: Option<OperationId>) -> Result<(), Refusal> {
        let close = if let Some(close) = close {
            let missing = Refusal::NotFound(Record::Close(close));
            let close = self.model.closes.get(&close).ok_or(missing)?;
            self.may_close(close.target, &self.closed_by(close.target)?)?;
            close.close
        } else {
            let mut newest = self.model.newest_closes();
            let newest = newest.find(|close| {
                let blocks = self.closed_by(close.target);
                blocks.is_ok_and(|blocks| self.may_close(close.target, &blocks).is_ok())
            });
            newest.ok_or(Refusal::NothingToUndo)?.close
        };
        self.drop_close(close);
        Ok(())
    }
}

/// Whether a close of `target` only takes `block` off this host's screens:
/// it lives on another host, was not opened from here, and is not itself what
/// the caller named.
pub(super) fn only_unshown(block: &Block, target: CloseTarget) -> bool {
    let elsewhere = block.borrowed || matches!(block.home, Home::Unmatched { .. });
    elsewhere && target != CloseTarget::Block(block.key)
}

/// Whether something may be going in a block. What its own host never said
/// about a borrowed one counts as going.
pub(super) fn may_be_running(block: &Block) -> bool {
    let run = block.run.as_ref();
    run.map_or(block.borrowed, |run| run.state.may_be_running())
}

const fn closing(close: &PendingClose) -> Closing {
    Closing {
        close: close.close,
        until: close.until,
    }
}
