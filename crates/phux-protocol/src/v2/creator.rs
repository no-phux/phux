//! The messages of a creator that is a separate program.
//!
//! It is a client like any other, on the same connection, that also sends
//! [`FromCreator`] and gets [`ToCreator`]. Three more field ids mean one
//! thing in all of them: 4 is the creator's generation, 5 the block and 6
//! its run.
//!
//! The server refuses a generation that is not the newest, a block the
//! creator does not own and an output or method it did not declare. An answer
//! counts only from the connection its request was sent on. `BLOCK_STARTED`,
//! `BLOCK_FAILED` and `ANSWER_TAKEN` count only from the registration that
//! holds the run.
//!
//! # Credit
//!
//! Every message after `CREATOR_REGISTER` costs its whole frame, the length
//! in front included, before any compression. An answer costs too. So the
//! server gives credit back once it has taken a message in, and never waits
//! for someone to read what it said. The credit a creator starts with is
//! never less than its longest message, which could not be sent otherwise.
//! One that spends more than it has gets an `ERROR` with the reason `credit`,
//! and the connection ends; its runs stay, as after any other cut.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::keys::{BlockKey, BlockRef, CreatorGeneration, HostKey, InstanceId, RunId, Stamp};
use super::names::{ExternalId, FlavorName, PluginId};
use super::open::{Extra, Kept, Open};
use super::party::{Party, Reach};
use super::run::{Outcome, RunState};
use super::status::Status;
use super::value::open_byte;

mod from;
mod to;

pub use from::*;
pub use to::*;

open_byte! {
    /// What became of input.
    pub enum InputVerdict {
        /// It was taken.
        Taken = 1,
        /// It was refused, and nothing happened.
        Refused = 2,
        /// None of it was: there was no room, or someone had just typed. It
        /// may be sent again.
        NotTaken = 3,
        /// Nobody can say. It is never sent again.
        Unknown = 4,
        /// Someone else alone may type there. Nothing happened.
        Held = 5,
        /// The program it was for does not read there now. Nothing happened.
        NoReader = 6,
    }
}

open_byte! {
    /// Why every view of a stream starts over.
    pub enum CutWhy {
        /// Its size changed.
        Resized = 1,
        /// The run is over, and this is the last picture.
        Final = 2,
        /// The creator lost its place.
        Restarted = 3,
    }
}

/// Someone, on a creator's word.
///
/// It is [`super::Claim`], and keeps a kind of party this build does not
/// know. It says nothing about how the creator
/// knows, because only the server may: everyone else reads it as
/// [`super::Evidence::Vouched`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[schemars(rename = "CreatorClaim")]
pub struct Claim {
    /// Who.
    pub party: Open<Party>,
    /// Their name.
    pub label: Option<String>,
}

/// Something a creator says exists. The same creator and `external` is
/// always the same block.
///
/// Announcing it again changes only its name, status, whom it acts for and
/// its reach. What is left out stays as it is; what has to go is named in
/// [`Self::clear`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Announce {
    /// The creator's own id for it. phux keeps it for good and may log it, so
    /// it must say nothing: never a title, a path or a person's name.
    pub external: ExternalId,
    /// Its preset.
    pub flavor: FlavorName,
    /// Its name.
    pub name: Option<String>,
    /// The name of the session to put it in. Absent: the host's intake. Only
    /// the first announcement decides, as with [`Self::started_by`].
    pub session: Option<String>,
    /// The block it lives and dies with.
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in.
    pub runs_in: Option<BlockRef>,
    /// Who started it.
    pub started_by: Option<Kept<Claim>>,
    /// Whose work it does. Unknown until it is said.
    pub acts_for: Option<Open<Role>>,
    /// Who may see that it exists. Only the owner until it is said.
    pub reach: Option<Reach>,
    /// Its status. It replaces the last one whole.
    pub status: Option<Kept<Status>>,
    /// What to set back to how it is before anything is said. A word this
    /// build does not know names something it does not have, and is ignored.
    #[serde(default)]
    pub clear: Vec<Open<Clear>>,
    /// The person who asked for it back after it was closed here. Absent:
    /// nobody did, and it stays closed.
    pub again: Option<Kept<Claim>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Something about an announced block that can be taken back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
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
}

/// Whose work an announced block does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
#[schemars(rename = "CreatorRole")]
pub enum Role {
    /// Nobody said.
    #[default]
    Unknown,
    /// One party's.
    One(Box<Kept<Claim>>),
    /// Several people or agents direct it.
    Shared,
}

/// What an announcement came to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Announced {
    /// It is a new block.
    New {
        /// The block.
        block: BlockRef,
        /// Its run.
        run: RunId,
    },
    /// It was a block already.
    Known {
        /// The block.
        block: BlockRef,
        /// Its run.
        run: RunId,
        /// What the server still has of its logs ([`RunAnswer::Kept`]).
        #[serde(default)]
        logs: BTreeMap<String, u64>,
    },
    /// Someone closed it here, and it stays closed.
    ClosedHere {
        /// The block it was.
        block: BlockRef,
        /// When.
        closed: Stamp,
    },
    /// Another live connection owns it.
    HeldElsewhere {
        /// The block.
        block: BlockRef,
        /// That connection's registration.
        generation: CreatorGeneration,
    },
}

/// Why an announced block is no longer there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Withdrawn {
    /// It ended.
    Ended {
        /// How.
        outcome: Open<Outcome>,
    },
    /// It was put away.
    Archived,
    /// It goes on, but is no longer shared here.
    NotShared,
}

/// What became of a run a creator wants to take back.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum RunAnswer {
    /// This registration owns it now.
    Kept {
        /// For each log, the highest `source_seq` the server has. What comes
        /// after it is all that needs sending. A log that is not here has
        /// nothing.
        #[serde(default)]
        logs: BTreeMap<String, u64>,
    },
    /// Its block is gone, and `BLOCK_CLOSED` says how the run ends.
    ClosedHere,
    /// Another live registration owns it. If that one goes away, this one is
    /// told.
    ///
    /// It also comes unasked, when a creator's own line takes a run back.
    HeldElsewhere {
        /// That registration.
        generation: CreatorGeneration,
    },
    /// It ended, by what the server knows, or the block has another run.
    /// Whatever is left of it ends now.
    Over,
}

/// Why a block that still has a run is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum GoneWhy {
    /// Someone closed it, or what it was in.
    Closed,
    /// It lived and died with another block.
    With {
        /// That block.
        block: BlockKey,
    },
}

/// A plugin's preset that stands on one of the creator's own.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Contributed {
    /// The name the plugin added.
    pub flavor: FlavorName,
    /// The plugin.
    pub from: PluginId,
}

/// Where a creator stands: what it may send, and what the server has on
/// record for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Standing {
    /// The host.
    pub host: HostKey,
    /// Its server process.
    pub server: InstanceId,
    /// What it may send.
    pub limits: Kept<Limits>,
    /// Every run it may take back: those of all the registrations it goes on
    /// from, or for one that goes on from none, those nobody holds.
    pub runs: Vec<Kept<OnRecord>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// How much a creator may send. More of one of these at once is not taken,
/// and more than [`Self::credit`] ends the connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Limits {
    /// Bytes in one log record.
    pub record: u64,
    /// Bytes in one snapshot.
    pub snapshot: u64,
    /// Bytes in the body of one event.
    pub event: u64,
    /// Questions one run may have open.
    pub asks: u64,
    /// Blocks it may have.
    pub blocks: u64,
    /// Bytes before it must wait for `CREDIT`.
    pub credit: u64,
}

/// One run a creator is on record for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OnRecord {
    /// The block.
    pub block: BlockRef,
    /// Its run.
    pub run: RunId,
    /// Its preset: one the creator declares, or did when the run began.
    pub flavor: FlavorName,
    /// The plugin's preset it was asked for by.
    pub contributed: Option<Kept<Contributed>>,
    /// The creator's own id for it, if it was announced.
    pub external: Option<ExternalId>,
    /// What the server last knew.
    pub state: RunState,
}

/// What starting a block really runs, for a person to judge.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct StartSummary {
    /// The program and its arguments.
    pub argv: Vec<String>,
    /// The directory.
    pub directory: Option<String>,
    /// The names of the variables it sets, never their values.
    #[serde(default)]
    pub env_names: Vec<String>,
    /// What else they should know first, in one line.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// The rest of what they should read, for the owner alone: what `note`
    /// leaves out, what the environment is set to. A line for each thing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<String>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}
