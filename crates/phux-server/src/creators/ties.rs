//! What a creator may tie its blocks to.
//!
//! Its word is taken with all rights, and what makes it say something may be
//! somebody else's: who types into a block or calls its methods is heard by
//! the creator. Only an outstanding call checked on both blocks can authorize
//! a new binding outside the creator's own blocks.

use std::time::{Duration, Instant};

use phux_core::Stamp;
use phux_core::block::{Block, BlockKey, BlockRef, Op, Reach};
use phux_protocol::kinds::Verb;
use phux_resource::creator::{CallFailed, Effect, FromCreator, MethodSpec, NamedBlock, RunAt};

use super::registry::{ConnId, Failed, Registry};
use super::{Around, Beside, Keep};

/// The block it lives and dies with, and the one it is seen running in.
pub(super) type Ties = (Option<BlockKey>, Option<BlockRef>);

/// A caller authorized this run to end with one particular block.
#[derive(Debug)]
pub(super) struct Binding {
    at: RunAt,
    parent: BlockKey,
    until: Instant,
    /// It was made, and is not made again.
    is_used: bool,
    /// Why it was refused last.
    refused: Option<String>,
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
            is_used: false,
            refused: None,
        })
    }

    pub(super) fn matches(&self, at: RunAt, parent: BlockKey) -> bool {
        !self.is_used && self.at == at && self.parent == parent && Instant::now() < self.until
    }

    pub(super) fn was_tried(&mut self, failed: Option<&Failed>) {
        self.is_used = failed.is_none();
        self.refused = failed.map(ToString::to_string);
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    pub(super) fn rebind(
        &mut self,
        id: ConnId,
        at: RunAt,
        ties: Ties,
        now: Stamp,
    ) -> Result<(), Failed> {
        self.about(id, at)?;
        self.may_rebind(id, at, ties)?;
        let op = Op::Rebind {
            block: at.block,
            bound_to: ties.0,
            runs_in: ties.1,
        };
        self.report(id, op, Beside::default(), now)
    }

    /// What a creator said, but that a call is not done which was to tie two
    /// blocks that are not tied now. The creator is told only of a refusal, and
    /// may have answered before it heard of that.
    pub(super) fn as_it_is(&self, id: ConnId, said: FromCreator) -> FromCreator {
        let FromCreator::BlockResult { request, answer } = said else {
            return said;
        };
        let answer = Result::from(answer).and_then(|done| {
            let untied = self.untied(id, request);
            untied.map_or(Ok(done), |why| Err(CallFailed::Refused { why }))
        });
        FromCreator::BlockResult {
            request,
            answer: answer.into(),
        }
    }

    fn untied(&self, id: ConnId, request: u32) -> Option<String> {
        let binding = self.waits.binding_of(id, request)?;
        let block = self.model.block(binding.at.block);
        if block.is_some_and(|block| block.bound_to == Some(binding.parent)) {
            return None;
        }
        let why = binding.refused.as_deref();
        Some(why.unwrap_or("its creator did not tie the two").to_owned())
    }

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
            && self.waits.binding(id, at, parent).is_some()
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
