//! What people and programs ask of the records, with everything only the
//! registry can say about it.

use std::collections::BTreeMap;
use std::fmt;

use phux_core::Stamp;
use phux_core::block::{
    Applied, BlockKey, Caller, Command, CreatorName, Delta, Facts, Filled, NewBlock, NewTab, Op,
    Opaque, Record, StartNow,
};
use sha2::{Digest as _, Sha256};

use super::registry::{Failed, Registry};
use super::{Around, Beside, Keep, Opening};

/// What a caller may do with a record.
pub type May<'a> = &'a dyn Fn(phux_core::Verb, &Record) -> bool;

/// What comes with a request.
pub struct Asked<'a> {
    /// What the caller's grant allows ([`phux_core::block::Given::may`]).
    pub may: May<'a>,
    /// The options of every new block, found by their digests.
    pub options: Vec<Opaque>,
    /// What a single new block had saved, when it is restored.
    pub saved: Option<Opaque>,
    /// How the new blocks are shown.
    pub opening: Opening,
}

impl fmt::Debug for Asked<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Asked")
            .field("options", &self.options)
            .field("saved", &self.saved)
            .field("opening", &self.opening)
            .finish_non_exhaustive()
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// Carry out what a person or a program asks of the records.
    ///
    /// The caller was authenticated, and `may` is its grant. `beside` has the
    /// options of new blocks by their digest, and what a restored one had
    /// saved.
    ///
    /// # Errors
    ///
    /// [`Failed`]; nothing changed.
    pub fn request(
        &mut self,
        caller: &Caller,
        command: &Command,
        mut asked: Asked<'_>,
        now: Stamp,
    ) -> Result<Applied, Failed> {
        let new = new_blocks(&command.op);
        let mut filled = Vec::new();
        let mut opens: BTreeMap<&CreatorName, usize> = BTreeMap::new();
        for block in &new {
            *opens.entry(&block.made_by.creator).or_default() += 1;
            filled.push(self.fill(block, caller)?);
        }
        for (creator, more) in opens {
            self.check_room(creator, more)?;
        }
        let external = new.iter().find_map(|new| {
            let id = new.external.as_ref()?;
            let creator = &new.made_by.creator;
            self.model
                .external(creator, id)
                .is_none()
                .then_some(creator)
        });
        if let Some(creator) = external {
            self.check_ids(creator)?;
        }
        let may = asked.may;
        self.carry_out(caller, command, &filled, may, now, |applied| {
            let mut beside = Beside {
                options: options_of(applied, &asked.options),
                ..Beside::default()
            };
            if let (Some(saved), [opened]) = (asked.saved.take(), &applied.reply.blocks[..]) {
                let digest = Sha256::digest(&saved.bytes).into();
                let put = Delta::PutSaved(opened.block, digest);
                applied.transition.deltas.push(put);
                beside.saved.insert(opened.block, saved);
            }
            let opening = std::mem::take(&mut asked.opening);
            let openings = applied.reply.blocks.iter();
            let openings = openings.map(|opened| (opened.block, opening.clone()));
            (beside, openings.collect())
        })
    }

    /// What only the server can say of a new block.
    fn fill(&self, new: &NewBlock, caller: &Caller) -> Result<Filled, Failed> {
        let started_by = caller.attribution();
        let made_by = &new.made_by;
        let declared = self.newest(&made_by.creator).and_then(|(_, at)| {
            let base = made_by.base.as_ref().unwrap_or(&made_by.flavor);
            at.declaration.flavor(base)
        });
        let Some(flavor) = declared else {
            if self.newest(&made_by.creator).is_some() {
                return Err(Failed::Not(format!("no flavor {}", made_by.flavor)));
            }
            // Core says that the creator is away, if that matters.
            let facts = Facts::UNSEEN;
            return Ok(Filled { facts, started_by });
        };
        if new.start == StartNow::Yes && !flavor.opens {
            let why = "it only ever begins at its creator";
            return Err(Failed::Not(why.to_owned()));
        }
        let facts = Facts {
            can_run_again: flavor.facts.can_run_again && new.external.is_none(),
            ..flavor.facts
        };
        Ok(Filled { facts, started_by })
    }
}

/// How to start each block this writes that for, found by digest.
pub(super) fn options_of(applied: &Applied, options: &[Opaque]) -> BTreeMap<BlockKey, Opaque> {
    let deltas = applied.transition.deltas.iter();
    let put = deltas.filter_map(|delta| {
        let Delta::PutOptions(block, digest) = delta else {
            return None;
        };
        let mut options = options.iter();
        let found = options.find(|it| Sha256::digest(&it.bytes).as_slice() == digest);
        found.map(|options| (*block, options.clone()))
    });
    put.collect()
}

/// Every new block in a request, in the order it lists them.
pub(super) fn new_blocks(op: &Op) -> Vec<&NewBlock> {
    match op {
        Op::Open { block, .. } => vec![block],
        Op::TabOpen { tab, .. } => blocks_of(tab).collect(),
        Op::SessionCreate { tabs, .. } | Op::SessionEnsure { tabs, .. } => {
            tabs.iter().flat_map(blocks_of).collect()
        }
        _ => Vec::new(),
    }
}

fn blocks_of(tab: &NewTab) -> impl Iterator<Item = &NewBlock> {
    let stacks = tab.layout.leaves().into_iter();
    stacks.flat_map(|stack| &stack.blocks)
}
