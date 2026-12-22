//! The messages of a creator that is a separate program.
//!
//! It is a client like any other, on the same connection, that also sends
//! [`FromCreator`] and gets [`ToCreator`]. Three more field ids mean one
//! thing in all of them: 4 is the creator's generation, 5 the block and 6
//! its run. The server refuses a generation that is not the newest, a block
//! the creator does not own and an output or method it did not declare.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::keys::{BlockKey, BlockRef, CreatorGeneration, HostKey, InstanceId, RunId, Stamp};
use super::names::{ExternalId, FlavorName};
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
    /// What a failed request promises.
    pub enum Failure {
        /// It was not tried.
        Refused = 1,
        /// It was tried and did not work.
        Failed = 2,
        /// Nobody knows whether it happened.
        Unknown = 3,
        /// Nothing the viewer can draw is something the creator can send.
        NoFormat = 4,
    }
}

open_byte! {
    /// What became of input.
    pub enum InputVerdict {
        /// It was taken.
        Taken = 1,
        /// It was refused, and nothing happened.
        Refused = 2,
        /// It was not taken, and nothing happened: someone was typing.
        NotTaken = 3,
        /// Nobody can say. It is never sent again.
        Unknown = 4,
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

/// Someone, on a creator's word. It says nothing about how the creator
/// knows, because only the server may: everyone else reads it as
/// [`super::Evidence::Vouched`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
/// its reach.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Announce {
    /// The creator's own id for it.
    pub external: ExternalId,
    /// Its preset.
    pub flavor: FlavorName,
    /// Its name.
    pub name: Option<String>,
    /// The name of the session to put it in. Absent: the host's intake.
    pub session: Option<String>,
    /// The block it lives and dies with.
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in.
    pub runs_in: Option<BlockRef>,
    /// Who started it.
    pub started_by: Option<Kept<Claim>>,
    /// Whose work it does.
    #[serde(default)]
    pub acts_for: Open<Role>,
    /// Who may see that it exists.
    #[serde(default = "owner_only")]
    pub reach: Reach,
    /// Its status.
    #[serde(default)]
    pub status: Kept<Status>,
    /// The person who asked for it back after it was closed here. Absent:
    /// nobody did, and it stays closed.
    pub again: Option<Kept<Claim>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

const fn owner_only() -> Reach {
    Reach::OwnerOnly
}

/// Whose work an announced block does.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// Nobody said.
    #[default]
    Unknown,
    /// One party's.
    One(Kept<Claim>),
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
        outcome: Outcome,
    },
    /// It was put away.
    Archived,
    /// It goes on, but is no longer shared here.
    NotShared,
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
    /// Every run of its that has not ended.
    pub runs: Vec<Kept<OnRecord>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// How much a creator may send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Limits {
    /// Bytes in one log record.
    pub record: u64,
    /// Bytes in one snapshot.
    pub snapshot: u64,
    /// Bytes of output before it must wait for `CREDIT`.
    pub output: u64,
}

/// One run a creator is on record for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OnRecord {
    /// The block.
    pub block: BlockRef,
    /// Its run.
    pub run: RunId,
    /// Its preset.
    pub flavor: FlavorName,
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
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}
