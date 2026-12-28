//! What a creator may do to core, already limited to what is its own.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use phux_core::OperationId;
use phux_core::Stamp;
use phux_core::block::{
    BlockKey, BlockRef, Claim, CreatorGeneration, ExternalId, FlavorName, Opaque, Open, Outcome,
    Reach, Role, RunId, Withdrawn,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use phux_core::session::MAX_NAME_BYTES;

use super::ask::Ask;
use super::declare::{Delivery, Flavor};
use super::input::InputVerdict;
use super::linked::{BlockIo, Local};
use super::output::{Cut, CutWhy, Item, NewRecord, NewSnapshot};
use super::tag::{AskId, Body, Tag};
use super::values::{Refused, Status, Stop};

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
        /// How. An outcome this build does not know is kept as it was.
        outcome: Open<Outcome>,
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
///
/// Said once when it begins, and again after every reconnect: that takes its
/// run back, so [`super::FromCreator::RunResumed`] is needed only for runs
/// core asked for.
///
/// Saying it again may change its name, its status, whose work it does and
/// its reach, and nothing else. What is left out stays as it was, and what is
/// to go is named in [`Self::clear`]. A name or a reach a person chose stays
/// either way.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announce {
    /// The creator's own id for it. The same id always means the same block
    /// on this host.
    ///
    /// Core keeps it for good, also after the thing is no longer shared
    /// ([`Withdrawn::NotShared`]), and may show it in a log. So it must say
    /// nothing: a random or running number, never a title, a path, a person's
    /// name or anything else private.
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
    /// The block it lives and dies with: one of the creator's own, or the one
    /// that its program runs in. Any other is refused.
    #[serde(default)]
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in, which is one of the same.
    #[serde(default)]
    pub runs_in: Option<BlockRef>,
    /// Who started it. Only the first announcement decides.
    #[serde(default)]
    pub started_by: Option<Claim>,
    /// Whose work it does. Unknown until it is said.
    #[serde(default)]
    pub acts_for: Option<Role>,
    /// Who may see that it exists. Only the owner until it is said.
    #[serde(default)]
    pub reach: Option<Reach>,
    /// What it is doing. It replaces the last status whole.
    #[serde(default)]
    pub status: Option<Status>,
    /// What to set back to how it is before anything is said. A word core does
    /// not know names something it does not have either, and is ignored.
    #[serde(default)]
    pub clear: BTreeSet<Clear>,
    /// The person who asked for it back, after someone closed it here.
    #[serde(default)]
    pub again: Option<Claim>,
}

impl Announce {
    /// Why core would refuse this whatever it has on record.
    ///
    /// # Errors
    ///
    /// [`Refused`] for a name or status that is too long. The people it names
    /// are checked by [`super::vouched`].
    pub fn check(&self) -> Result<(), Refused> {
        let names = [&self.name, &self.session];
        let long = |name: &&Option<String>| {
            name.as_ref()
                .is_some_and(|name| name.len() > MAX_NAME_BYTES)
        };
        if names.iter().any(long) {
            return Err(Refused::new(format!(
                "a name is over {MAX_NAME_BYTES} bytes"
            )));
        }
        self.status.as_ref().map_or(Ok(()), Status::check)
    }
}

/// Something said about an announced block that can be taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Clear {
    /// Its name.
    Name,
    /// Its status.
    Status,
    /// Whose work it does.
    ActsFor,
    /// Who may see it: only the owner again.
    Reach,
    /// A word of a newer creator.
    #[serde(other)]
    Unknown,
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
        /// What core still has of its logs ([`RunAnswer::Kept`]).
        #[serde(default)]
        logs: BTreeMap<Tag, u64>,
    },
    /// Someone closed it here, so it stays closed. The creator says no more
    /// about it until a person asks for it.
    ClosedHere {
        /// The block it was.
        block: BlockRef,
        /// When.
        closed: Stamp,
    },
    /// Another live registration owns it. If that one goes away, this one is
    /// told and may announce it again.
    HeldElsewhere {
        /// The block.
        block: BlockRef,
        /// That registration.
        generation: CreatorGeneration,
    },
}

/// Core's answer to a creator that says it still has a run. There always is
/// one: a creator that is not told would go on with something nobody can see.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunAnswer {
    /// This registration owns it now.
    Kept {
        /// The highest number core has of the creator's own
        /// ([`NewRecord::source_seq`]), for each log. What comes after it is
        /// all that needs sending. A log that is not here has nothing.
        #[serde(default)]
        logs: BTreeMap<Tag, u64>,
    },
    /// Its block is gone. The run must not go on by itself: how it ends is
    /// said beside this ([`Gone`]).
    ClosedHere,
    /// Another live registration owns it. If that one goes away, this one is
    /// told and may resume it.
    ///
    /// This one may come without being asked. Then the creator the run
    /// belongs to is back with its proof and has taken it, and whoever held it
    /// meanwhile lets go of it.
    HeldElsewhere {
        /// That registration.
        generation: CreatorGeneration,
    },
    /// It ended, by what core knows, or it is another run than the block's.
    /// Whatever the creator still has of it ends now. When it was the block's
    /// newest, viewers may still ask what is left to see of it.
    Over,
}

/// How a block left that had a run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Gone {
    /// Why.
    pub why: GoneWhy,
    /// How to end the run.
    pub how: Stop,
}

/// Why a block left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GoneWhy {
    /// Someone closed it, or what it was in.
    Closed,
    /// It lived and died with that block, which is gone.
    With {
        /// That block.
        block: BlockKey,
    },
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

    /// Take back whatever a creator's own id names, whoever held its run last
    /// and whatever became of it.
    fn withdraw_external(
        &self,
        generation: CreatorGeneration,
        external: ExternalId,
        why: Withdrawn,
    );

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
        self.report(Report::BlockEnded {
            outcome: outcome.into(),
        });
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

    /// Take back something by the creator's own id, without holding its run:
    /// it stopped being shared while phux was away. Say it before
    /// [`Self::list_done`]; what is only left out of the list keeps its name.
    pub fn withdraw_external(&self, external: ExternalId, why: Withdrawn) {
        self.core.withdraw_external(self.generation, external, why);
    }

    /// Tie a block to others anew, as when a conversation goes on somewhere
    /// else. Both links are replaced; one left out is removed. A new one goes
    /// only to a block that [`Announce::bound_to`] could name, in the same
    /// session, and not while the block is shared with others. Else a call has
    /// to be out that names the block to bind to ([`super::BlockArg::ties`]).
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
            Self::New { block, run } | Self::Known { block, run, .. } => Some((block.block, *run)),
            Self::ClosedHere { .. } | Self::HeldElsewhere { .. } => None,
        }
    }
}
