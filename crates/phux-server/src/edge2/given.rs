//! What a client asks, as core takes it.

use std::collections::{BTreeMap, BTreeSet};

use phux_core::block::{
    Caller, Command, CreatorGeneration, CreatorName, Facts, Filled, FlavorRef, Given, HostKey,
    NewBlock, NewTab, Op, Record,
};
use phux_core::{InstanceId, OperationId, Verb};
use phux_protocol::v2 as wire;
use sha2::{Digest, Sha256};
use thiserror::Error;

use super::convert::{Mismatch, same};

/// One `APPLY`, read and found whole.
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
    /// A bug.
    #[error(transparent)]
    Mismatch(#[from] Mismatch),
}

impl Asked {
    /// Take in a request.
    ///
    /// `declared` is what a creator registered on this host, `here`, says of
    /// a flavor. What runs on another host is not asked about: that host
    /// knows, and this one could only guess.
    ///
    /// # Errors
    ///
    /// [`Unfit`] when the options are not the ones the request names.
    pub fn read(
        operation: wire::OperationId,
        op: &wire::Op,
        options: Vec<wire::Opaque>,
        caller: &Caller,
        here: HostKey,
        declared: &dyn Fn(&FlavorRef) -> Option<Facts>,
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
        let elsewhere = matches!(&op, Op::Open { on: Some(host), .. } if *host != here);
        let filled = new.iter().map(|new| Filled {
            facts: (!elsewhere)
                .then_some(&new.made_by)
                .and_then(declared)
                .unwrap_or(Facts::UNSEEN),
            started_by: caller.attribution(),
        });
        Ok(Self {
            filled: filled.collect(),
            options,
            command: Command {
                operation: OperationId::from_bytes(*operation.as_bytes()),
                op,
            },
        })
    }

    /// Everything core needs beside the request.
    pub fn given<'a>(
        &'a self,
        server: InstanceId,
        creators: &'a BTreeMap<CreatorName, BTreeSet<CreatorGeneration>>,
        may: &'a dyn Fn(Verb, &Record) -> bool,
    ) -> Given<'a> {
        Given {
            server,
            creators,
            filled: &self.filled,
            may,
            // Only the 1.x adapter says otherwise. This is the one place in
            // here that says it at all.
            line1: false,
        }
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
