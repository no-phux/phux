//! What a client asks, as core takes it.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Applied, Caller, Command, CreatorGeneration, CreatorName, Evidence, Facts, Filled, FlavorRef,
    Given, Model, NewBlock, NewTab, Op, Record, Refusal, apply,
};
use phux_core::{FreshKeys, InstanceId, OperationId, Stamp, Verb};
use phux_protocol::v2 as wire;
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::convert::{Mismatch, same};
use super::named::missing;
use super::seen::{Seen, Viewer};

/// What a request meets: this host as it is, and who sends it.
#[derive(Clone, Copy)]
pub struct Ground<'a> {
    /// The host's records.
    pub model: &'a Model,
    /// This server process.
    pub server: InstanceId,
    /// Every registration that is live now.
    pub creators: &'a BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>,
    /// What a creator registered here says of a flavor.
    pub declared: &'a dyn Fn(&FlavorRef) -> Option<Facts>,
    /// Who asks, as core knows it.
    pub caller: &'a Caller,
    /// What the sender can see.
    pub viewer: &'a Viewer<'a>,
    /// What its grant allows. It is not asked about what the sender can't
    /// see: the answer to that is always no.
    pub may: &'a dyn Fn(Verb, &Record) -> bool,
}

impl std::fmt::Debug for Ground<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ground")
            .field("server", &self.server)
            .field("caller", &self.caller)
            .field("viewer", &self.viewer)
            .finish_non_exhaustive()
    }
}

/// One `APPLY` that core took. Commit it, then run its effects.
#[derive(Debug, Clone)]
pub struct Asked {
    /// The request.
    pub command: Command,
    /// The options that came beside it: one for each new block, in order, or
    /// the one to run a block again with. Their digests are the request's.
    pub options: Vec<wire::Opaque>,
    /// What core gives for it.
    pub applied: Applied,
}

/// Why an `APPLY` was not done. Say it with [`super::No::not_done`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum NotDone {
    /// It never got to core.
    #[error(transparent)]
    Unfit(#[from] Unfit),
    /// Core refused it.
    #[error(transparent)]
    Refused(#[from] Refusal),
}

/// An `APPLY` that does not hold together. Nothing happened.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Unfit {
    /// Too few or too many options came with it.
    #[error("the request needs options for {needs} blocks, and {came} came with it")]
    Options {
        /// How many it needs.
        needs: usize,
        /// How many came.
        came: usize,
    },
    /// The request has the digest of other bytes.
    #[error("options {0} are not the ones the request has the digest of")]
    Digest(usize),
    /// It names something its sender can't see, or that is not there.
    #[error("{0} does not exist")]
    Missing(Record),
    /// It looks for a session by a name that a hidden one has. That it is
    /// taken can't be kept from someone who may make sessions.
    #[error("{HIDDEN_IN_THE_WAY}")]
    NameTaken,
    /// It chooses the key of a new block. One that is taken would tell that
    /// there is such a block.
    #[error("only another host chooses a key")]
    ChosenKey,
    /// It opens a block by its creator's own id for it. People can guess
    /// those, and the answer would be the block.
    #[error("only its creator opens a block by its own id for it")]
    ForeignId,
    /// A bug.
    #[error(transparent)]
    Mismatch(#[from] Mismatch),
}

/// All that is said of what the sender can't see.
pub(super) const HIDDEN_IN_THE_WAY: &str = "something you can't see is in the way";

impl Asked {
    /// Read a request, check it against what its sender can see, and have
    /// core carry it out. All in one step, on the same records: nothing can
    /// be hidden in between.
    ///
    /// It can't be one of core's requests that only the server makes: those
    /// have no form in the protocol. What runs on another host gets no facts
    /// from here: that host knows, and this one could only guess.
    ///
    /// # Errors
    ///
    /// [`NotDone`]. Nothing is to be committed.
    pub fn carry_out(
        operation: wire::OperationId,
        op: &wire::Op,
        options: Vec<wire::Opaque>,
        ground: &Ground<'_>,
        now: Stamp,
        fresh: &mut dyn FreshKeys,
    ) -> Result<Self, NotDone> {
        let op: Op = same(op).map_err(Unfit::from)?;
        let new = new_blocks(&op);
        let operation = OperationId::from_bytes(*operation.as_bytes());
        let model = ground.model;
        let viewer = ground.viewer.asking_as(ground.caller.block, model);
        let seen = Seen {
            model,
            viewer: &viewer,
        };
        // One sent before gets its first answer, whatever became of what it
        // names.
        if model.receipt(operation).is_none() {
            check_options(&op, &new, &options)?;
            ground.check(&op, &new, &seen)?;
        }
        let elsewhere = matches!(&op, Op::Open { on: Some(host), .. } if *host != model.host());
        let filled = new.iter().map(|new| Filled {
            facts: (!elsewhere)
                .then_some(&new.made_by)
                .and_then(ground.declared)
                .unwrap_or(Facts::UNSEEN),
            started_by: ground.caller.attribution(),
        });
        let filled: Vec<_> = filled.collect();
        let may = |verb, record: &Record| !seen.hides(record) && (ground.may)(verb, record);
        let given = Given {
            server: ground.server,
            creators: ground.creators,
            filled: &filled,
            may: &may,
            // Only the 1.x adapter says otherwise. This is the one place in
            // here that says it at all.
            line1: false,
        };
        let command = Command { operation, op };
        let applied = apply(model, &command, &given, ground.caller, now, fresh)?;
        Ok(Self {
            command,
            options,
            applied,
        })
    }
}

fn check_options(op: &Op, new: &[&NewBlock], options: &[wire::Opaque]) -> Result<(), Unfit> {
    let digests = match op {
        Op::RunAgain { options_digest, .. } => options_digest.iter().collect(),
        _ => new
            .iter()
            .map(|new| &new.options_digest)
            .collect::<Vec<_>>(),
    };
    if digests.len() != options.len() {
        return Err(Unfit::Options {
            needs: digests.len(),
            came: options.len(),
        });
    }
    // Of the bytes as they came. JSON written again may be other bytes.
    let is = |options: &wire::Opaque| <[u8; 32]>::from(Sha256::digest(&options.bytes));
    let mut pairs = digests.into_iter().zip(options);
    let wrong = pairs.position(|(said, options)| *said != is(options));
    wrong.map_or(Ok(()), |at| Err(Unfit::Digest(at + 1)))
}

impl Ground<'_> {
    fn check(&self, op: &Op, new: &[&NewBlock], seen: &Seen<'_>) -> Result<(), Unfit> {
        for new in new {
            self.check_ids(new)?;
        }
        if let Some(record) = missing(op, seen) {
            return Err(Unfit::Missing(record));
        }
        // It would be answered with that session.
        if let Op::SessionEnsure { name, .. } = op {
            let mut sessions = self.model.sessions();
            let hidden =
                sessions.any(|row| row.name == *name && !seen.viewer.sees_session(row.key));
            if hidden {
                return Err(Unfit::NameTaken);
            }
        }
        Ok(())
    }

    /// Who may say which block a new one is. The answer is the same whether
    /// there is such a block or not.
    fn check_ids(&self, new: &NewBlock) -> Result<(), Unfit> {
        let all = self.viewer.sees_all();
        let link = matches!(self.caller.evidence, Evidence::Relayed { .. });
        // One that is only shown here has the key it has on its own host.
        if new.key.is_some() && !link && !(new.borrow && all) {
            return Err(Unfit::ChosenKey);
        }
        let creator = self.caller.creator.as_ref();
        let own = creator.is_some_and(|creator| creator.name == new.made_by.creator);
        if new.external.is_some() && !own && !all {
            return Err(Unfit::ForeignId);
        }
        Ok(())
    }
}

/// Every block a request makes, in the order core takes them.
fn new_blocks(op: &Op) -> Vec<&NewBlock> {
    match op {
        Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
            tabs.iter().flat_map(in_tab).collect()
        }
        Op::TabOpen { tab, .. } => in_tab(tab),
        Op::Open { block, .. } => vec![block],
        _ => Vec::new(),
    }
}

fn in_tab(tab: &NewTab) -> Vec<&NewBlock> {
    let stacks = tab.layout.leaves().into_iter();
    stacks.flat_map(|stack| &stack.blocks).collect()
}
