//! [`apply()`]: the one function that changes a [`Model`].
//!
//! It works on a copy. Whatever a request does, the result is held to the
//! same checks before anyone sees it: no locked tab emptied, every rule
//! ([`Model::check`]) kept, every row readable again. A request that fails
//! one is refused whole.
//!
//! Which records changed, their new revisions and what happened are worked
//! out by comparing the copy with the original, so no request can forget to
//! say.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::ids::{BlockRef, HostKey};
use super::model::Model;
use super::names::CreatorName;
use super::open::Open;
use super::party::{ActsFor, Attribution, Evidence, Party};
use super::record::{Block, Home};
use super::request::{Filled, NewBlock, NewTab, Op, StartNow};
use super::rule::Record;
use crate::activation::Stamp;
use crate::actor::{Actor, PrincipalId, Verb};
use crate::keys::{CreatorGeneration, FreshKeys, InstanceId, OperationId};

mod answer;
mod arrange;
mod blocks;
mod close;
mod commit;
#[cfg(test)]
mod cost;
mod events;
mod forget;
mod holders;
mod locks;
mod open;
mod place;
mod restart;
mod rows;
mod runs;
mod sessions;
mod stops;
mod tabs;
mod undo;
mod work;

pub use answer::{
    Applied, Closing, Delta, Effect, Event, Gone, Opened, Receipt, Refusal, Reply, Transition,
};
pub use restart::Fate;
pub(in crate::block) use rows::{Touched, changes};
pub use sessions::{RESERVED, means_something_else};
pub use undo::Undo;
use work::Work;

/// One request and the id a retry repeats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Command {
    /// Chosen by the caller. A request sent again with the same id is
    /// carried out once and answered twice, while its receipt is kept.
    pub operation: OperationId,
    /// What to do.
    pub op: Op,
}

/// Who makes a request, as far as the server confirmed it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Caller {
    /// The principal and its client.
    pub actor: Actor,
    /// The block that is calling, set only when the server confirmed it.
    pub block: Option<BlockRef>,
    /// How sure the server is of `block`, or of the principal without one.
    pub evidence: Evidence,
    /// The name to remember it by.
    pub label: Option<String>,
    /// The creator on this connection, set only once it registered.
    pub creator: Option<Registered>,
}

/// A creator as it is registered now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registered {
    /// Its name.
    pub name: CreatorName,
    /// Its registration. An earlier one of the same creator may not report.
    pub generation: CreatorGeneration,
}

impl Caller {
    /// The server itself.
    #[must_use]
    pub const fn server() -> Self {
        Self {
            actor: Actor::system(),
            block: None,
            evidence: Evidence::Issued,
            label: None,
            creator: None,
        }
    }

    /// The caller as a record keeps it: the block if one is calling, else
    /// the principal.
    #[must_use]
    pub fn attribution(&self) -> Attribution {
        let party = self.block.map_or_else(
            || Party::Principal(self.actor.principal.clone().into()),
            Party::Block,
        );
        Attribution {
            party: party.into(),
            evidence: self.evidence.clone().into(),
            label: self.label.clone(),
        }
    }

    fn is_server(&self) -> bool {
        self.actor.principal == PrincipalId::System
    }

    /// Whether the caller is `block`'s creator. One of the same name on
    /// another host is not.
    fn made(&self, block: &Block) -> bool {
        let creator = self.creator.as_ref();
        block.home == Home::Here
            && creator.is_some_and(|creator| creator.name == block.made_by.creator)
    }

    /// Whose work the caller does: what its own block acts for, or whom its
    /// principal stands in for.
    fn acts_for(&self, model: &Model) -> Option<Attribution> {
        let block = self.block.and_then(|block| model.local(block));
        let block = block.and_then(|key| model.block(key));
        if let Some(Open::Known(ActsFor::One(who))) = block.map(|block| &block.acts_for) {
            return Some(who.known.clone());
        }
        let behind = self.actor.on_behalf_of.clone()?;
        Some(Attribution {
            party: Party::Principal(behind.into()).into(),
            evidence: Evidence::Issued.into(),
            label: None,
        })
    }
}

/// What the server knows and the request can't say.
#[derive(Clone, Copy)]
pub struct Given<'a> {
    /// This server process. It goes on every run started or resumed.
    pub server: InstanceId,
    /// Every registration that is live now, by creator: one creator may have
    /// several, each with its own runs. A creator that is missing can start
    /// nothing, and one that is not among them may say nothing. What phux
    /// starts goes to the newest.
    pub creators: &'a BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>,
    /// One for each new block in the request, in the order it lists them.
    pub filled: &'a [Filled],
    /// Whether the caller's grant allows a verb on a record. Asked about
    /// every record a request names or takes with it, before anything is
    /// final.
    ///
    /// [`Verb::Create`] is asked of the session a block opens in and of the
    /// other host it runs on, of the host for a new session, and of the block
    /// for running it again. [`Verb::Observe`] is asked of a creator's id that
    /// already names a block. Reports about runs are not asked about.
    pub may: &'a dyn Fn(Verb, &Record) -> bool,
    /// The caller speaks 1.x, through the server's adapter. It may send
    /// [`Op::SessionArrange`] and [`Op::SessionAwait`], use names 2.0 keeps for itself, and hear the
    /// first answer to another principal's request, all as in 1.x.
    pub line1: bool,
}

impl std::fmt::Debug for Given<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Given")
            .field("server", &self.server)
            .field("creators", &self.creators)
            .field("filled", &self.filled)
            .field("line1", &self.line1)
            .finish_non_exhaustive()
    }
}

/// Carry out one request against `model`, which is not changed.
///
/// The caller first refuses ids it keeps as used but has no receipt for, such
/// as one it could not read or one from 1.x. A report has no id worth
/// keeping: the server hands each to this once, in the order its creator sent
/// it, and never again.
///
/// On success the caller commits [`Applied::transition`] durably, mirrors it
/// with [`Model::commit`], then runs the effects. A request already answered
/// gets its first answer again.
///
/// # Errors
///
/// A [`Refusal`]; nothing is to be committed.
pub fn apply(
    model: &Model,
    command: &Command,
    given: &Given<'_>,
    caller: &Caller,
    now: Stamp,
    fresh: &mut dyn FreshKeys,
) -> Result<Applied, Refusal> {
    if let Some(registered) = &caller.creator {
        let live = given.creators.get(&registered.name);
        if !live.is_some_and(|live| live.contains(&registered.generation)) {
            return Err(Refusal::NotTheOwner);
        }
    }
    if let Some(receipt) = model.receipt(command.operation) {
        return replay(receipt, command, given, caller);
    }
    if given.filled.len() != new_blocks(&command.op) {
        return Err(Refusal::Invalid("the server described another request"));
    }
    if only_from_server(&command.op) && !caller.is_server() {
        return Err(Refusal::NotTheOwner);
    }
    let mut work = Work::new(model, command, given, caller, now, fresh);
    work.carry_out(&command.op)?;
    work.finish(&command.op)
}

fn replay(
    receipt: &Receipt,
    command: &Command,
    given: &Given<'_>,
    caller: &Caller,
) -> Result<Applied, Refusal> {
    // 1.x answers anyone, except for a session that was only looked up.
    let anyone = given.line1 && !matches!(command.op, Op::SessionEnsure { .. });
    if receipt.op != command.op || !(is_theirs(receipt, caller) || anyone) {
        return Err(Refusal::Reused);
    }
    Ok(first_answer(receipt))
}

/// What an earlier request did, for the one who made it. `None` when no
/// receipt of theirs is kept.
#[must_use]
pub fn answered(model: &Model, operation: OperationId, caller: &Caller) -> Option<Applied> {
    let receipt = model.receipt(operation)?;
    is_theirs(receipt, caller).then(|| first_answer(receipt))
}

fn is_theirs(receipt: &Receipt, caller: &Caller) -> bool {
    receipt.actor.principal == caller.actor.principal
        && receipt.actor.on_behalf_of == caller.actor.on_behalf_of
}

fn first_answer(receipt: &Receipt) -> Applied {
    Applied {
        operation: receipt.operation,
        transition: Transition::default(),
        effects: Vec::new(),
        reply: receipt.reply.clone(),
        replayed: true,
    }
}

/// How many blocks a request asks to make.
fn new_blocks(op: &Op) -> usize {
    let in_tab = |tab: &NewTab| -> usize {
        let stacks = tab.layout.leaves().into_iter();
        stacks.map(|stack| stack.blocks.len()).sum()
    };
    match op {
        Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
            tabs.iter().map(in_tab).sum()
        }
        Op::TabOpen { tab, .. } => in_tab(tab),
        Op::Open { .. } => 1,
        _ => 0,
    }
}

const fn only_from_server(op: &Op) -> bool {
    matches!(
        op,
        Op::CloseExpired { .. }
            | Op::OwedSettled { .. }
            | Op::SetFacts { .. }
            | Op::StartAgain { .. }
            | Op::HandOver { .. }
            | Op::ForgetIds { .. }
    )
}

/// Whether a request reports what happened instead of asking for something.
/// A report has no receipt.
fn is_report(op: &Op) -> bool {
    let announces = matches!(op, Op::Open { block, .. } if announces(block));
    announces || only_from_server(op) || is_run_report(op)
}

/// Whether an answer to this is kept: not for a report.
pub(in crate::block) fn leaves_receipt(op: &Op) -> bool {
    !is_report(op)
}

/// Whether opening this only says that it exists. Its creator's id for it
/// makes it safe to say again, and saying it again must do its work again: the
/// creator may have registered anew in between.
fn announces(new: &NewBlock) -> bool {
    new.start == StartNow::AlreadyRunning && new.external.is_some()
}

const fn is_run_report(op: &Op) -> bool {
    matches!(
        op,
        Op::RunStarted { .. }
            | Op::RunResumed { .. }
            | Op::RunEnded { .. }
            | Op::RunLost { .. }
            | Op::RunSaved { .. }
            | Op::Withdraw { .. }
    )
}
