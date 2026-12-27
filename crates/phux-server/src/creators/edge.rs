//! What a client asks over protocol 2, in one step with everything the
//! registry has to say about it.
//!
//! [`edge2::Asked::carry_out`] checks a request against what its sender can
//! see and has core carry it out, on records that must not change in between.
//! The registry owns those records and is the only one that commits, so the
//! two meet here.

use std::collections::BTreeMap;
use std::fmt;

use phux_core::Stamp;
use phux_core::block::{
    Block, BlockKey, Caller, CreatorName, Delta, FlavorRef, Op, Opaque, StartNow,
};
use phux_protocol::v2 as wire;
use phux_protocol::wire::frame::ErrorCode;
use phux_resource::creator::{Declaration, Flavor, Need};
use sha2::{Digest, Sha256};

use super::registry::{Failed, Registry, base_of, newest_of};
use super::request::{May, new_blocks, options_of};
use super::{Around, Beside, Keep, Opening};
use crate::edge2::{self, Ground, No, Viewer};

/// A block that somebody starts.
#[derive(Debug, Clone, Copy)]
pub enum Starts<'a> {
    /// Nobody was given a right on it by its name yet.
    New(&'a Block),
    /// It is there, and runs what it did.
    Again(&'a Block),
}

/// Refuses a caller that lacks what starting this block takes.
pub type MayOpen<'a> = &'a dyn Fn(&Need, Starts<'_>) -> Result<(), No>;

/// Refuses to change a block from the first to the second.
pub type MayGo<'a> = &'a dyn Fn(&Block, &Block) -> Result<(), No>;

/// One `APPLY`, and who sends it.
pub struct Apply<'a> {
    /// The sender's name for it.
    pub operation: wire::OperationId,
    /// What it asks.
    pub op: &'a wire::Op,
    /// The options that came beside it.
    pub options: Vec<wire::Opaque>,
    /// What a block that is started again runs, when its sender did not say.
    pub runs: Option<Opaque>,
    /// Who asks, as core knows it. The server has authenticated it.
    pub caller: &'a Caller,
    /// What the sender can see.
    pub viewer: &'a Viewer<'a>,
    /// What its grant allows.
    pub may: May<'a>,
    /// Whether it allows what starting a block takes, by its flavor.
    pub may_open: MayOpen<'a>,
    /// Whether a block may go where this puts it, whatever way that is.
    pub may_go: MayGo<'a>,
    /// How the new blocks are shown.
    pub opening: Opening,
}

impl fmt::Debug for Apply<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Apply")
            .field("operation", &self.operation)
            .field("op", &self.op)
            .field("caller", &self.caller)
            .finish_non_exhaustive()
    }
}

impl<K: Keep, A: Around> Registry<K, A> {
    /// Carry out what a client asks and store it. Its effects have run when
    /// this returns, and [`Around::news`] has heard of it.
    ///
    /// Answer with [`edge2::applied`] on [`Self::model`].
    ///
    /// # Errors
    ///
    /// [`No`], ready to be sent; nothing changed.
    pub fn apply_for(&mut self, mut ask: Apply<'_>, now: Stamp) -> Result<edge2::Asked, No> {
        let (opening, runs) = (ask.opening.clone(), ask.runs.take());
        let mut asked = self.would(ask, now)?;
        if asked.applied.replayed {
            return Ok(asked);
        }
        let options = asked.options.iter().map(|options| Opaque {
            format: options.format.as_str().into(),
            bytes: options.bytes.clone(),
        });
        let options: Vec<_> = options.chain(runs).collect();
        if let Op::RunAgain {
            block,
            options_digest: None,
            ..
        } = asked.command.op
        {
            let runs = options.iter().map(|options| Sha256::digest(&options.bytes));
            let runs = runs.map(|digest| Delta::PutOptions(block, digest.into()));
            asked.applied.transition.deltas.extend(runs);
        }
        let beside = Beside {
            options: options_of(&asked.applied, &options),
            ..Beside::default()
        };
        let opened = asked.applied.reply.blocks.iter();
        let openings = opened.map(|opened| (opened.block, opening.clone()));
        let cause = (&asked.command.op, Some(asked.command.operation));
        self.settle(cause, &asked.applied, beside, openings.collect(), now)
            .map_err(|why| not_stored(&why))?;
        Ok(asked)
    }

    /// What it would do now, if it were asked with [`Self::apply_for`]. Nothing
    /// changes.
    ///
    /// # Errors
    ///
    /// [`No`], as it would be refused.
    pub fn would(&mut self, ask: Apply<'_>, now: Stamp) -> Result<edge2::Asked, No> {
        let conns = &self.conns;
        let ground = Ground {
            model: &self.model,
            server: self.server,
            creators: &self.ready,
            declared: &|made_by: &FlavorRef| {
                let base = made_by.base.as_ref().unwrap_or(&made_by.flavor);
                let (_, at) = newest_of(conns, &made_by.creator)?;
                Some(at.declaration.flavor(base)?.facts)
            },
            caller: ask.caller,
            viewer: ask.viewer,
            may: ask.may,
        };
        let asked = edge2::Asked::carry_out(
            ask.operation,
            ask.op,
            ask.options,
            &ground,
            now,
            self.keys.source(),
        )
        .map_err(|why| No::not_done(&why, &ground, now))?;
        if !asked.applied.replayed {
            self.check_new(&asked.command.op)?;
            self.check_starts(&asked, ask.may_open)?;
            for now in puts(&asked) {
                if let Some(was) = self.model.block(now.key) {
                    (ask.may_go)(was, now)?;
                }
            }
        }
        Ok(asked)
    }

    /// The declared flavor of a block, from whoever holds its run. `None`
    /// while nobody does.
    #[must_use]
    pub fn flavor_of(&self, key: BlockKey) -> Option<&Flavor> {
        let (id, _) = self.owner(key)?;
        let block = self.model.block(key)?;
        self.registration(id)?.declaration.flavor(base_of(block))
    }

    /// What a creator declares that starts things. `None` while it is away.
    #[must_use]
    pub fn declared_by(&self, creator: &CreatorName) -> Option<&Declaration> {
        Some(&self.newest(creator)?.1.declaration)
    }

    /// Ask for every block that this starts whether its sender may.
    fn check_starts(&self, asked: &edge2::Asked, may: MayOpen<'_>) -> Result<(), No> {
        for starts in puts(asked).filter_map(|row| starts(asked, row)) {
            let (Starts::New(row) | Starts::Again(row)) = starts;
            let made_by = self.newest(&row.made_by.creator);
            let flavor = made_by.and_then(|(_, at)| at.declaration.flavor(base_of(row)));
            if let Some(flavor) = flavor {
                may(&flavor.open_need, starts)?;
            }
        }
        Ok(())
    }

    /// What only the registry can refuse about new blocks: core knows neither
    /// what a creator declares nor how much it may have.
    fn check_new(&self, op: &Op) -> Result<(), No> {
        let mut opens: BTreeMap<&CreatorName, usize> = BTreeMap::new();
        for new in new_blocks(op) {
            let made_by = &new.made_by;
            *opens.entry(&made_by.creator).or_default() += 1;
            if new.external.is_some() {
                // Facts of a creator's own things differ, and only it can say
                // that there is such a thing.
                let why = "a creator announces what is its own; nobody opens it for it";
                return Err(No::new(ErrorCode::Unsupported, "foreign_id", why));
            }
            let Some((_, at)) = self.newest(&made_by.creator) else {
                // Core said that it is away, if that matters.
                continue;
            };
            let base = made_by.base.as_ref().unwrap_or(&made_by.flavor);
            let Some(flavor) = at.declaration.flavor(base) else {
                let why = format!("{} has no flavor {}", made_by.creator, made_by.flavor);
                return Err(No::new(ErrorCode::NotFound, "no_flavor", why));
            };
            if new.start == StartNow::Yes && !flavor.opens {
                let why = "it only ever begins at its creator";
                return Err(No::new(ErrorCode::InvalidCommand, "never_opened", why));
            }
        }
        for (creator, more) in opens {
            self.check_room(creator, more).map_err(|why| {
                No::new(ErrorCode::ResourceExhausted, "too_many", why.to_string())
            })?;
        }
        Ok(())
    }
}

/// Every block that this writes.
fn puts(asked: &edge2::Asked) -> impl Iterator<Item = &Block> {
    let deltas = asked.applied.transition.deltas.iter();
    deltas.filter_map(|delta| match delta {
        Delta::PutBlock(row) => Some(&**row),
        _ => None,
    })
}

/// How this starts that block, if it does. Other options make it a new one: a
/// right on what it was says nothing of what it will be.
fn starts<'a>(asked: &edge2::Asked, row: &'a Block) -> Option<Starts<'a>> {
    match &asked.command.op {
        Op::RunAgain {
            block,
            options_digest: None,
            ..
        } if *block == row.key => Some(Starts::Again(row)),
        Op::RunAgain { block, .. } if *block == row.key => Some(Starts::New(row)),
        _ => {
            let mut opened = asked.applied.reply.blocks.iter();
            let is_opened = opened.any(|opened| opened.block == row.key);
            is_opened.then_some(Starts::New(row))
        }
    }
}

fn not_stored(why: &Failed) -> No {
    No::new(ErrorCode::InternalError, "not_stored", why.to_string())
}
