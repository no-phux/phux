//! One start of a block until it ends, and the closes that end it.

use serde::{Deserialize, Serialize};

use super::facts::EndsWith;
use super::ids::HostKey;
use super::names::CreatorName;
use super::open::{Extra, Kept, Open};
use super::party::Attribution;
use crate::activation::{ProcIdentity, Stamp};
use crate::keys::{
    BlockKey, CreatorGeneration, InstanceId, OperationId, RunId, SessionKey, TabKey,
};

/// One start of a block, until it ends.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Run {
    /// Its number, per block.
    pub id: RunId,
    /// The server process that started it.
    pub server: InstanceId,
    /// The creator's registration that owns it. An older one is refused.
    pub generation: CreatorGeneration,
    /// Where it is in its life.
    pub state: RunState,
    /// When it was started.
    pub started: Stamp,
    /// When it ended, if it has.
    pub ended: Option<Stamp>,
    /// How it ended, once known.
    pub outcome: Option<Open<Outcome>>,
    /// A supervised process, when there is one, to tell "still running" from
    /// "gone" after a restart.
    pub proc: Option<Kept<ProcIdentity>>,
    /// How it was asked to stop, if it was. Whoever has it next is asked the
    /// same, also when it was lost in between. Absent in older rows. A way
    /// this build does not know is kept, and means [`StopBy::Asking`] here:
    /// nothing is killed at once by mistake.
    #[serde(default)]
    pub stop: Option<Open<StopBy>>,
    /// Why it never started, for a person: one line of its creator's. Not in
    /// the outcome, where an older build would no longer know the outcome.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// How a run is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StopBy {
    /// Asked first, and killed after the server's grace period.
    Asking,
    /// Killed at once.
    Force,
}

impl Run {
    /// Whether someone asked to have it killed at once.
    pub(super) const fn killed_at_once(&self) -> bool {
        matches!(&self.stop, Some(Open::Known(StopBy::Force)))
    }
}

impl Run {
    /// Whether the run's state, its end and its outcome say the same thing:
    /// an end and an outcome exactly when it ended or failed, and failed
    /// exactly when it never started.
    #[must_use]
    pub fn agrees(&self) -> bool {
        let over = matches!(self.state, RunState::Ended | RunState::Failed);
        let known = self.outcome.as_ref().and_then(Open::known);
        self.ended.is_some() == over
            && self.outcome.is_some() == over
            && known.is_none_or(|outcome| outcome.ends_in() == self.state)
    }
}

/// Where a run is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// Asked to start; its creator has not said it did.
    Starting,
    /// Running.
    Running,
    /// Asked to stop; the end has not been seen.
    Stopping,
    /// It ended.
    Ended,
    /// It never started.
    Failed,
    /// Nobody holds it, and it may still be running.
    Lost,
}

impl RunState {
    /// Whether it may still be running, seen or not.
    #[must_use]
    pub const fn may_be_running(self) -> bool {
        !matches!(self, Self::Ended | Self::Failed)
    }
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// A process exited.
    Exited {
        /// Its exit code.
        code: i32,
    },
    /// A signal ended a process.
    Signaled {
        /// The signal number.
        signal: i32,
    },
    /// Something that is not a process finished.
    Finished {
        /// Whether it worked.
        ok: bool,
    },
    /// It never started.
    NotStarted {
        /// The creator's word for how far it got.
        stage: String,
        /// The OS error, when there is one.
        errno: Option<i32>,
    },
    /// It ended while nobody was watching.
    Unobserved,
}

impl Outcome {
    /// The state a run with this outcome is in.
    #[must_use]
    pub const fn ends_in(&self) -> RunState {
        match self {
            Self::NotStarted { .. } => RunState::Failed,
            _ => RunState::Ended,
        }
    }
}

/// What a close names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CloseTarget {
    /// One block, and everything bound to it.
    Block(BlockKey),
    /// Whatever the tab holds when the close lands.
    Tab(TabKey),
    /// A whole session.
    Session(SessionKey),
}

/// A close that can still be undone. Stored, so an upgrade keeps it and
/// every client sees when it lands.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingClose {
    /// The request that asked for it.
    pub close: OperationId,
    /// Who asked.
    pub by: Kept<Attribution>,
    /// What it closes.
    pub target: CloseTarget,
    /// When they asked. The newest close is the last one asked for, whatever
    /// its undo time.
    pub asked: Stamp,
    /// When it lands.
    pub until: Stamp,
    /// Kill what it closes at once when it lands. Without this it is asked to
    /// stop first and killed after the server's grace period. Either way it
    /// ends: nothing goes on unseen.
    pub force: bool,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A close its block's own host has not confirmed yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Owed {
    /// The host that must be told.
    pub host: HostKey,
    /// The block to close there. It has already left this host's records.
    pub block: BlockKey,
    /// The request that asked for it.
    pub close: OperationId,
    /// Since when.
    pub since: Stamp,
    /// Kill it at once, without asking it to stop first.
    #[serde(default)]
    pub force: bool,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A run on this host that must end and whose block is already gone.
///
/// What [`Owed`] is for another host. It is kept until its creator or the server
/// says the run is over, so that a crash can't leave a program running that
/// nothing remembers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingStop {
    /// The block it ran.
    pub block: BlockKey,
    /// Who runs it.
    pub creator: CreatorName,
    /// The run as it was when its block went, process and registration
    /// included.
    pub run: Kept<Run>,
    /// What a restart of the server means for it.
    pub ends_with: EndsWith,
    /// The block it was bound to, if that is why it had to go.
    #[serde(default)]
    pub bound_to: Option<BlockKey>,
    /// The request that ended its block.
    pub close: OperationId,
    /// Since when.
    pub since: Stamp,
    /// Kill it at once, without asking it to stop first.
    #[serde(default)]
    pub force: bool,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}
