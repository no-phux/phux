//! What a client asks, as core takes it.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Applied, Caller, Command, CreatorGeneration, CreatorName, Facts, Filled, FlavorRef, Given,
    Model, NewBlock, NewTab, Op, Record, Refusal, apply,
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

/// One `APPLY`, read and found whole. Everything it names is there and seen
/// by its sender.
///
/// It can't be one of core's requests that only the server makes: those have
/// no form in the protocol.
#[derive(Debug, Clone)]
pub struct Asked {
    /// The request.
    pub command: Command,
    /// The options that came beside it: one for each new block, in order, or
    /// the one to run a block again with. Their digests are the request's.
    pub options: Vec<wire::Opaque>,
    filled: Vec<Filled>,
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
    /// A bug.
    #[error(transparent)]
    Mismatch(#[from] Mismatch),
}

/// All that is said of what the sender can't see.
pub(super) const HIDDEN_IN_THE_WAY: &str = "something you can't see is in the way";

impl Asked {
    /// Take in a request.
    ///
    /// What runs on another host gets no facts from here: that host knows,
    /// and this one could only guess.
    ///
    /// # Errors
    ///
    /// [`Unfit`] when the options are not the ones the request names, or
    /// when it names what its sender can't see.
    pub fn read(
        operation: wire::OperationId,
        op: &wire::Op,
        options: Vec<wire::Opaque>,
        ground: &Ground<'_>,
    ) -> Result<Self, Unfit> {
        let op: Op = same(op)?;
        let new = new_blocks(&op);
        let digests = match &op {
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
        let mut pairs = digests.into_iter().zip(&options);
        if let Some(at) = pairs.position(|(said, options)| *said != is(options)) {
            return Err(Unfit::Digest(at + 1));
        }
        let operation = OperationId::from_bytes(*operation.as_bytes());
        // One sent before gets its first answer, whatever became of what it
        // names.
        if ground.model.receipt(operation).is_none() {
            ground.check(&op)?;
        }
        let here = ground.model.host();
        let elsewhere = matches!(&op, Op::Open { on: Some(host), .. } if *host != here);
        let filled = new.iter().map(|new| Filled {
            facts: (!elsewhere)
                .then_some(&new.made_by)
                .and_then(ground.declared)
                .unwrap_or(Facts::UNSEEN),
            started_by: ground.caller.attribution(),
        });
        Ok(Self {
            filled: filled.collect(),
            options,
            command: Command { operation, op },
        })
    }

    /// Have core carry it out. Commit what it gives, then run the effects.
    ///
    /// # Errors
    ///
    /// Core's [`Refusal`]. Say it with [`super::No::refused`].
    pub fn carry_out(
        &self,
        ground: &Ground<'_>,
        now: Stamp,
        fresh: &mut dyn FreshKeys,
    ) -> Result<Applied, Refusal> {
        let seen = ground.seen();
        let may = |verb, record: &Record| !seen.hides(record) && (ground.may)(verb, record);
        let given = Given {
            server: ground.server,
            creators: ground.creators,
            filled: &self.filled,
            may: &may,
            // Only the 1.x adapter says otherwise. This is the one place in
            // here that says it at all.
            line1: false,
        };
        apply(
            ground.model,
            &self.command,
            &given,
            ground.caller,
            now,
            fresh,
        )
    }
}

impl<'a> Ground<'a> {
    pub(super) const fn seen(&self) -> Seen<'a> {
        Seen {
            model: self.model,
            viewer: self.viewer,
        }
    }

    fn check(&self, op: &Op) -> Result<(), Unfit> {
        let seen = self.seen();
        if let Some(record) = missing(op, &seen) {
            return Err(Unfit::Missing(record));
        }
        // It would be answered with that session.
        if let Op::SessionEnsure { name, .. } = op {
            let mut sessions = self.model.sessions();
            let hidden =
                sessions.any(|row| row.name == *name && !self.viewer.sees_session(row.key));
            if hidden {
                return Err(Unfit::NameTaken);
            }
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
