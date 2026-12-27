//! What a creator may tie its blocks to.
//!
//! Its word is taken with all rights, and what makes it say something may be
//! somebody else's: who types into a block or calls its methods is heard by
//! the creator. Only an outstanding call checked on both blocks can authorize
//! a new binding outside the creator's own blocks.

use std::time::{Duration, Instant};

use phux_core::block::{Block, BlockKey, BlockRef, Reach};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{Effect, MethodSpec, NamedBlock, RunAt};

use super::registry::{ConnId, Failed, Registry};
use super::{Around, Keep};

/// The block it lives and dies with, and the one it is seen running in.
pub(super) type Ties = (Option<BlockKey>, Option<BlockRef>);

/// A caller authorized this run to end with one particular block.
#[derive(Debug)]
pub(super) struct Binding {
    at: RunAt,
    parent: BlockKey,
    until: Instant,
}

impl Binding {
    pub(super) fn authorized(
        spec: &MethodSpec,
        at: Option<RunAt>,
        named: Option<NamedBlock>,
    ) -> Option<Self> {
        if spec.name.as_str() != "ends_with" || spec.effect != Effect::Write {
            return None;
        }
        let organizes = spec.need.verbs.contains(Verb::Organize);
        let other = spec.names.as_ref()?.need.verbs.contains(Verb::Organize);
        if !organizes || !other {
            return None;
        }
        Some(Self {
            at: at?,
            parent: named?.block,
            until: Instant::now() + Duration::from_millis(spec.timeout_ms.into()),
        })
    }

    pub(super) fn matches(&self, at: RunAt, parent: BlockKey) -> bool {
        self.at == at && self.parent == parent && Instant::now() < self.until
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// The program of this connection runs in `block`, so whoever may type
    /// there started it.
    pub fn runs_in(&mut self, id: ConnId, block: BlockKey) {
        if let Some(conn) = self.conns.get_mut(&id) {
            conn.runs_in = Some(block);
        }
    }

    /// Refuse to tie anything to what is neither the creator's own nor the
    /// block that its program runs in.
    pub(super) fn may_tie(&self, id: ConnId, ties: Ties) -> Result<(), Failed> {
        self.each(ties).try_for_each(|to| self.is_near(id, to))
    }

    /// Refuse to tie a block anew where others than the owner may be behind
    /// it, or where it would go to another session with all that is bound to
    /// it. What stays as it was is not asked about, and a tie may always go.
    pub(super) fn may_rebind(&mut self, id: ConnId, at: RunAt, ties: Ties) -> Result<(), Failed> {
        let Some(block) = self.model.block(at.block) else {
            return Ok(());
        };
        // A caller may bind two blocks in the same session, never move them
        // or replace a previous relationship on the creator's word.
        if let (Some(parent), None) = ties
            && block.bound_to.is_none()
            && block.runs_in.is_none()
            && self
                .model
                .block(parent)
                .is_some_and(|to| to.session == block.session)
            && self.waits.take_binding(id, at, parent)
        {
            return Ok(());
        }
        let old: Vec<_> = self.each((block.bound_to, block.runs_in)).collect();
        let mut new = self.each(ties).filter(|to| !old.contains(to));
        new.try_for_each(|to| {
            self.is_near(id, to)?;
            self.is_unshared_beside(block, to)
        })
    }

    fn each(&self, (bound_to, runs_in): Ties) -> impl Iterator<Item = BlockRef> + use<K, A> {
        let bound_to = bound_to.map(|key| self.here(key));
        bound_to.into_iter().chain(runs_in)
    }

    /// Says the same of a block that is not there.
    fn is_near(&self, id: ConnId, to: BlockRef) -> Result<(), Failed> {
        let is_here = to.host == self.model.host();
        let runs_in = self.conns.get(&id).and_then(|conn| conn.runs_in);
        if is_here && (runs_in == Some(to.block) || self.is_own(id, to.block).is_ok()) {
            return Ok(());
        }
        let why = "a block can be tied only to one of its creator's own, or to the one its \
                   creator runs in";
        Err(Failed::Not(why.to_owned()))
    }

    fn is_unshared_beside(&self, block: &Block, to: BlockRef) -> Result<(), Failed> {
        let is_beside = |to: &Block| to.session == block.session;
        let why = if block.reach == Reach::Granted {
            "a block that others may reach is not tied to another one"
        } else if !self.model.block(to.block).is_some_and(is_beside) {
            "a block is tied only to one in its own session"
        } else {
            return Ok(());
        };
        Err(Failed::Not(why.to_owned()))
    }
}
