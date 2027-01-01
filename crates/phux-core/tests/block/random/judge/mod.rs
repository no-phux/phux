//! What must be true of every answer, said from the owner's promises and not
//! from how the model works. Nothing here asks the model where a block is,
//! what is closing or whether it is sound; each is worked out again from the
//! plain records.

use std::collections::BTreeSet;

use phux_core::block::{Applied, Block, BlockKey, CloseTarget, Op, PlaceAt, Refusal, TabKey};
use phux_core::{InstanceId, OperationId, SessionKey, Stamp};

use super::machine::{Ask, Creators, Done};
use view::View;

mod closing;
mod edits;
mod follow;
pub mod heirs;
mod held;
pub mod history;
pub mod ids;
pub mod memory;
mod places;
mod refusals;
mod runs;
mod sound;
mod tree;
mod undoing;
pub mod view;

/// A promise that was not kept.
#[derive(Debug, Clone)]
pub struct Fault {
    pub promise: &'static str,
    pub what: String,
}

pub type Faults = Vec<Fault>;

/// Record a fault unless `kept`.
pub fn hold(out: &mut Faults, kept: bool, promise: &'static str, what: impl FnOnce() -> String) {
    if !kept {
        let what = what();
        out.push(Fault { promise, what });
    }
}

/// One request and what it met.
pub struct Case<'a> {
    pub before: &'a View,
    /// The same as `before` when it was refused.
    pub after: &'a View,
    pub op: &'a Op,
    pub operation: OperationId,
    pub ask: &'a Ask,
    pub now: Stamp,
    pub server: InstanceId,
    pub creators: &'a Creators,
    pub applied: Option<&'a Applied>,
    /// For an undo, the request it names, if it was ever carried out.
    pub undone: Option<Undone<'a>>,
}

/// A request to undo: the records it met and those it left.
#[derive(Clone, Copy)]
pub struct Undone<'a> {
    pub before: &'a View,
    pub after: &'a View,
    pub op: &'a Op,
}

impl<'a> Undone<'a> {
    pub fn find(done: &'a [Done], op: &Op) -> Option<Self> {
        let Op::Undo { original } = op else {
            return None;
        };
        // A forgotten request may have been carried out twice; the last one
        // left the receipt.
        let mut done = done.iter().rev();
        let done = done.find(|done| done.command.operation == *original)?;
        Some(Self {
            before: &done.before,
            after: &done.after,
            op: &done.command.op,
        })
    }

    pub fn tabs(&self) -> BTreeSet<TabKey> {
        let keys = self.before.tabs.keys().chain(self.after.tabs.keys());
        let changed = keys.filter(|key| {
            let (was, is) = (self.before.tabs.get(key), self.after.tabs.get(key));
            was.map(undoing::tab) != is.map(undoing::tab)
        });
        changed.copied().collect()
    }

    pub fn sessions(&self) -> BTreeSet<SessionKey> {
        let keys = self.before.sessions.keys();
        let changed = keys.filter(|key| {
            let (was, is) = (self.before.sessions.get(key), self.after.sessions.get(key));
            was.map(undoing::session) != is.map(undoing::session)
        });
        changed.copied().collect()
    }

    pub fn blocks(&self) -> BTreeSet<BlockKey> {
        let blocks = self.before.blocks.values();
        let changed = blocks.filter(|was| {
            let is = self.after.blocks.get(&was.key);
            Some(undoing::block(was)) != is.map(undoing::block)
        });
        changed.map(|block| block.key).collect()
    }
}

/// Whether the caller speaks as a registration that is there now, if it
/// speaks as a creator at all.
pub fn is_heard(case: &Case<'_>) -> bool {
    let by = case.ask.caller.creator.as_ref();
    by.is_none_or(|by| {
        let live = case.creators.get(&by.name);
        live.is_some_and(|live| live.contains(&by.generation))
    })
}

impl Case<'_> {
    pub fn gone(&self) -> BTreeSet<BlockKey> {
        let keys = self.before.blocks.keys();
        keys.filter(|key| !self.after.blocks.contains_key(key))
            .copied()
            .collect()
    }

    pub fn made(&self) -> BTreeSet<BlockKey> {
        let keys = self.after.blocks.keys();
        keys.filter(|key| !self.before.blocks.contains_key(key))
            .copied()
            .collect()
    }

    /// The block a report or a request about a run names, as it was.
    pub fn op_block(&self) -> Option<&Block> {
        match self.op {
            Op::StartAgain { block, .. }
            | Op::HandOver { block, .. }
            | Op::RunStarted { block, .. } => self.before.blocks.get(block),
            _ => None,
        }
    }

    /// What a close that lands with this request names.
    pub fn landing(&self) -> Option<CloseTarget> {
        match self.op {
            // An ephemeral session ends with its last process: that close
            // is not held for undo.
            Op::Close {
                target,
                undo_for_ms,
                ..
            } if *undo_for_ms == 0 || self.before.empties_ephemeral(*target) => Some(*target),
            Op::CloseExpired { close } => self.before.closes.get(close).map(|row| row.target),
            _ => None,
        }
    }

    /// The one block a request puts somewhere, and where.
    pub fn placing(&self) -> Option<(BlockKey, &PlaceAt)> {
        match self.op {
            Op::Place { block, at } => Some((*block, at)),
            Op::Open { at, .. } => {
                let new = self.made();
                new.first().map(|block| (*block, at))
            }
            _ => None,
        }
    }

    /// A block that was here and is announced or asked for again.
    pub fn found(&self) -> Option<&Block> {
        let Op::Open { .. } = self.op else {
            return None;
        };
        let opened = self.applied?.reply.blocks.first()?;
        self.before.blocks.get(&opened.block)
    }

    pub fn at(&self, key: BlockKey) -> &Block {
        &self.after.blocks[&key]
    }
}

/// A request was carried out.
pub fn accepted(case: &Case<'_>, out: &mut Faults) {
    sound::check(case.after, out);
    if !out.is_empty() {
        // The rest reads records that must be sound.
        return;
    }
    hold(
        out,
        is_heard(case),
        "an earlier registration of a creator is not heard",
        || format!("{:?}, here: {:?}", case.ask.caller, case.creators),
    );
    edits::check(case, out);
    places::check(case, out);
    held::check(case, out);
    closing::check(case, out);
    undoing::check(case, out);
    runs::check(case, out);
    follow::check(case, out);
}

/// A request was refused: for a reason that is true.
pub fn refused(case: &Case<'_>, refusal: &Refusal, out: &mut Faults) {
    refusals::check(case, refusal, out);
}
