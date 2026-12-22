//! What a creator may do to core, already limited to what is its own.

use std::sync::Arc;

use phux_core::OperationId;
use phux_core::Stamp;
use phux_core::block::{
    BlockKey, BlockRef, CreatorGeneration, ExternalId, FlavorName, Opaque, Outcome, Reach, RunId,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::ask::Ask;
use super::declare::{Delivery, Flavor};
use super::input::InputVerdict;
use super::linked::{BlockIo, Local};
use super::output::{Cut, CutWhy, Item, NewRecord, NewSnapshot};
use super::tag::{AskId, Body, Tag};
use super::values::{Claim, Refused, Status};

/// One run, as the registration that owns it names it. Everything a creator
/// says about a run carries all three, and core drops what names an old
/// registration or an old run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RunAt {
    /// The block.
    pub block: BlockKey,
    /// Its run.
    pub run: RunId,
    /// The registration that owns it.
    pub generation: CreatorGeneration,
}

/// Something a creator says about one of its runs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Report {
    /// It ended. Nothing about it may follow.
    BlockEnded {
        /// How.
        outcome: Outcome,
    },
    /// The creator can no longer say anything about it, and it may still be
    /// running.
    BlockLost,
    /// What it is doing now.
    BlockStatus(Status),
    /// More of an output.
    BlockOutput {
        /// The output.
        output: Tag,
        /// What is new.
        item: Item,
    },
    /// What a later run would need, to be kept now: nobody can ask a creator
    /// that is gone. It replaces what was kept before.
    BlockKeep {
        /// It, at most [`phux_core::block::MAX_SAVED_BYTES`].
        #[serde(with = "super::text::opaque")]
        saved: Opaque,
    },
    /// Something happened that subscribers may want to hear.
    BlockEvent {
        /// The event.
        name: Tag,
        /// Its body.
        #[serde(with = "super::text::opaque")]
        body: Opaque,
    },
    /// It asks something, or asks it anew.
    BlockAsk(Box<Ask>),
    /// It no longer asks that.
    BlockUnask {
        /// The question.
        ask: AskId,
    },
    /// What became of input that was named.
    InputTaken {
        /// The input.
        operation: OperationId,
        /// What became of it.
        verdict: InputVerdict,
    },
}

/// Something that already exists on the creator's side.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announce {
    /// The creator's own id for it. The same id always means the same block
    /// on this host.
    pub external: ExternalId,
    /// What it is.
    pub flavor: FlavorName,
    /// Its name.
    #[serde(default)]
    pub name: Option<String>,
    /// The name of the session it would like to be in, if it is allowed
    /// there. Only the first announcement decides.
    #[serde(default)]
    pub session: Option<String>,
    /// The block it lives and dies with.
    #[serde(default)]
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in.
    #[serde(default)]
    pub runs_in: Option<BlockRef>,
    /// Who started it. Only the first announcement decides.
    #[serde(default)]
    pub started_by: Option<Claim>,
    /// Whose work it does.
    #[serde(default)]
    pub acts_for: Role,
    /// Who may see that it exists.
    #[serde(default = "owner_only")]
    pub reach: Reach,
    /// What it is doing.
    #[serde(default)]
    pub status: Status,
    /// The person who asked for it back, after someone closed it here.
    #[serde(default)]
    pub again: Option<Claim>,
}

const fn owner_only() -> Reach {
    Reach::OwnerOnly
}

/// Whose work something does, as its creator says it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// The creator can't say.
    #[default]
    Unknown,
    /// One party's.
    One(Claim),
    /// Several people direct it. Each record says who wrote it.
    Shared,
}

/// Core's answer to an [`Announce`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Announced {
    /// It has a block now.
    New {
        /// The block.
        block: BlockRef,
        /// Its run.
        run: RunId,
    },
    /// It already had one, and this registration owns its run now.
    Known {
        /// The block.
        block: BlockRef,
        /// Its run.
        run: RunId,
    },
    /// Someone closed it here, so it stays closed. The creator says no more
    /// about it until a person asks for it.
    ClosedHere {
        /// The block it was.
        block: BlockRef,
        /// When.
        closed: Stamp,
    },
    /// Another live registration owns it.
    HeldElsewhere {
        /// The block.
        block: BlockRef,
        /// That registration.
        generation: CreatorGeneration,
    },
}

/// Why a creator takes something back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Withdrawn {
    /// It ended.
    Ended {
        /// How.
        outcome: Outcome,
    },
    /// It was put away. It may come back.
    Archived,
    /// It is no longer shared with phux. Core forgets its name and its
    /// output too.
    NotShared,
}

/// Core, as a linked creator reaches it. The server implements this; a
/// creator only ever holds a [`BlockPort`] or a [`CreatorPort`].
///
/// A creator may be called with core's state lock held, so none of these may
/// take it: they queue.
pub trait CoreSide: Send + Sync + std::fmt::Debug {
    /// Take a report.
    fn report(&self, at: RunAt, report: Report);

    /// Where one stream goes. Asked once per run and output, so that a chunk
    /// costs no lookup.
    fn stream(&self, at: RunAt, output: &Tag) -> Arc<dyn StreamSide>;

    /// Take an announcement, and `io` to reach what it announces.
    fn announce(
        &self,
        generation: CreatorGeneration,
        announce: Announce,
        io: Arc<dyn BlockIo>,
    ) -> Local<Result<Announced, Refused>>;

    /// Take back an announced block.
    fn withdraw(&self, at: RunAt, why: Withdrawn);

    /// Tie a block to others anew. Both links are replaced.
    fn rebind(&self, at: RunAt, bound_to: Option<BlockKey>, runs_in: Option<BlockRef>);

    /// Everything that still exists has been announced or resumed. What was
    /// not is lost.
    fn list_done(&self, generation: CreatorGeneration);
}

/// Where one stream goes.
pub trait StreamSide: Send + Sync + std::fmt::Debug {
    /// The next change, for every viewer.
    fn chunk(&self, seq: u64, body: Body);

    /// A new picture, for every viewer.
    fn cut(&self, why: CutWhy, cut: Cut);
}

/// An output or event the flavor did not declare, or one it declared with
/// another delivery.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{name} is not declared")]
pub struct Undeclared {
    /// The name that was used.
    pub name: String,
}

/// What a creator may do about one run. Clones speak for the same run.
#[derive(Debug, Clone)]
pub struct BlockPort {
    at: RunAt,
    flavor: Arc<Flavor>,
    core: Arc<dyn CoreSide>,
}

impl BlockPort {
    /// A port for one run of a block of `flavor`. Only core makes one.
    #[must_use]
    pub fn new(at: RunAt, flavor: Arc<Flavor>, core: Arc<dyn CoreSide>) -> Self {
        Self { at, flavor, core }
    }

    /// The run.
    #[must_use]
    pub const fn at(&self) -> RunAt {
        self.at
    }

    /// It ended. Nothing said after this is heard.
    pub fn ended(&self, outcome: Outcome) {
        self.report(Report::BlockEnded { outcome });
    }

    /// Nobody here holds it any more, and it may still be running.
    pub fn lost(&self) {
        self.report(Report::BlockLost);
    }

    /// What it is doing now.
    pub fn status(&self, status: Status) {
        self.report(Report::BlockStatus(status));
    }

    /// Keep this for a later run, in place of what was kept before. Core may
    /// also ask ([`BlockIo::save`]), but not once this creator is gone.
    pub fn keep(&self, saved: Opaque) {
        self.report(Report::BlockKeep { saved });
    }

    /// Something happened.
    pub fn event(&self, name: Tag, body: Opaque) {
        self.report(Report::BlockEvent { name, body });
    }

    /// Ask, or change what is asked.
    pub fn ask(&self, ask: Ask) {
        self.report(Report::BlockAsk(Box::new(ask)));
    }

    /// Stop asking.
    pub fn withdraw_ask(&self, ask: &AskId) {
        self.report(Report::BlockUnask { ask: ask.clone() });
    }

    /// What became of input whose verdict was not known when it was given
    /// ([`BlockIo::input`]).
    pub fn input_taken(&self, operation: OperationId, verdict: InputVerdict) {
        self.report(Report::InputTaken { operation, verdict });
    }

    /// The writer of a stream. A stream has one: it counts the chunks.
    ///
    /// # Errors
    ///
    /// [`Undeclared`] unless the flavor declares `output` as a stream.
    pub fn stream(&self, output: &str) -> Result<StreamWriter, Undeclared> {
        let output = self.declared(output, Delivery::Stream)?;
        Ok(StreamWriter {
            seq: 0,
            side: self.core.stream(self.at, &output),
        })
    }

    /// The writer of a log.
    ///
    /// # Errors
    ///
    /// [`Undeclared`] unless the flavor declares `output` as a log.
    pub fn log(&self, output: &str) -> Result<LogWriter, Undeclared> {
        let output = self.declared(output, Delivery::Log)?;
        Ok(LogWriter(self.clone(), output))
    }

    /// The writer of a snapshot.
    ///
    /// # Errors
    ///
    /// [`Undeclared`] unless the flavor declares `output` as a snapshot.
    pub fn snapshot(&self, output: &str) -> Result<SnapshotWriter, Undeclared> {
        let output = self.declared(output, Delivery::Snapshot)?;
        Ok(SnapshotWriter(self.clone(), output))
    }

    fn declared(&self, output: &str, delivery: Delivery) -> Result<Tag, Undeclared> {
        let found = self.flavor.output(output);
        found
            .filter(|spec| spec.delivery == delivery)
            .map(|spec| spec.name.clone())
            .ok_or_else(|| Undeclared {
                name: output.to_owned(),
            })
    }

    fn report(&self, report: Report) {
        self.core.report(self.at, report);
    }
}

/// Writes one stream and numbers it.
#[derive(Debug)]
pub struct StreamWriter {
    seq: u64,
    side: Arc<dyn StreamSide>,
}

impl StreamWriter {
    /// Go on after `seq`, for a run taken back after an upgrade.
    #[must_use]
    pub const fn after(mut self, seq: u64) -> Self {
        self.seq = seq;
        self
    }

    /// The number of the last chunk, or zero. A cut made now says this.
    #[must_use]
    pub const fn seq(&self) -> u64 {
        self.seq
    }

    /// Send the next change and return its number.
    pub fn write(&mut self, body: impl Into<Body>) -> u64 {
        self.seq += 1;
        self.side.chunk(self.seq, body.into());
        self.seq
    }

    /// Start over for everyone from `cut`.
    pub fn cut(&self, why: CutWhy, cut: Cut) {
        self.side.cut(why, cut);
    }
}

/// Writes one log.
#[derive(Debug, Clone)]
pub struct LogWriter(BlockPort, Tag);

impl LogWriter {
    /// Add a record.
    pub fn add(&self, record: NewRecord) {
        self.0.report(Report::BlockOutput {
            output: self.1.clone(),
            item: Item::Record(record),
        });
    }
}

/// Writes one snapshot.
#[derive(Debug, Clone)]
pub struct SnapshotWriter(BlockPort, Tag);

impl SnapshotWriter {
    /// Replace the value.
    pub fn set(&self, value: NewSnapshot) {
        self.0.report(Report::BlockOutput {
            output: self.1.clone(),
            item: Item::Snapshot(value),
        });
    }
}

/// What a linked creator may do about itself. A new one comes with every
/// registration.
#[derive(Debug, Clone)]
pub struct CreatorPort {
    generation: CreatorGeneration,
    flavors: Arc<[Arc<Flavor>]>,
    core: Arc<dyn CoreSide>,
}

impl CreatorPort {
    /// A port for one registration. Only core makes one.
    #[must_use]
    pub fn new(
        generation: CreatorGeneration,
        flavors: Arc<[Arc<Flavor>]>,
        core: Arc<dyn CoreSide>,
    ) -> Self {
        Self {
            generation,
            flavors,
            core,
        }
    }

    /// The registration.
    #[must_use]
    pub const fn generation(&self) -> CreatorGeneration {
        self.generation
    }

    /// Announce something that already exists. A port comes back when the
    /// block is this registration's to speak for.
    pub fn announce(
        &self,
        announce: Announce,
        io: Arc<dyn BlockIo>,
    ) -> Local<Result<(Announced, Option<BlockPort>), Refused>> {
        let mut flavors = self.flavors.iter();
        let flavor = flavors
            .find(|flavor| flavor.name == announce.flavor)
            .cloned();
        let this = self.clone();
        Box::pin(async move {
            let flavor = flavor.ok_or_else(|| Refused::new("the flavor is not declared"))?;
            let answer = this.core.announce(this.generation, announce, io).await?;
            let port = answer.owned().map(|(block, run)| {
                let at = RunAt {
                    block,
                    run,
                    generation: this.generation,
                };
                BlockPort::new(at, flavor, this.core)
            });
            Ok((answer, port))
        })
    }

    /// Take back an announced block.
    pub fn withdraw(&self, at: RunAt, why: Withdrawn) {
        self.core.withdraw(at, why);
    }

    /// Tie a block to others anew, as when a conversation goes on somewhere
    /// else. Both links are replaced; one left out is removed.
    pub fn rebind(&self, at: RunAt, bound_to: Option<BlockKey>, runs_in: Option<BlockRef>) {
        self.core.rebind(at, bound_to, runs_in);
    }

    /// The whole list has been given. Runs left out of it are lost.
    pub fn list_done(&self) {
        self.core.list_done(self.generation);
    }
}

impl Announced {
    /// The run this registration now speaks for, if it does.
    #[must_use]
    pub const fn owned(&self) -> Option<(BlockKey, RunId)> {
        match self {
            Self::New { block, run } | Self::Known { block, run } => Some((block.block, *run)),
            Self::ClosedHere { .. } | Self::HeldElsewhere { .. } => None,
        }
    }
}
