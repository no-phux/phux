//! One start of a block until it ends, and the closes that end it.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::facts::EndsWith;
use super::keys::{
    BlockKey, CreatorGeneration, HostKey, InstanceId, OperationId, RunId, SessionKey, Stamp, TabKey,
};
use super::names::CreatorName;
use super::open::{Extra, Kept, Open};
use super::party::Attribution;

/// One start of a block, until it ends.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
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
    /// How it was asked to stop, if it was. It stays once the run has ended.
    /// Absent from older servers. A way this build does not know means
    /// [`StopBy::Asking`].
    #[serde(default)]
    pub stop: Option<Open<StopBy>>,
    /// Why it never started, for a person: one plain line of its creator's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub why: Option<String>,
}

/// How a run is asked to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StopBy {
    /// Asked first, and killed after the server's grace period.
    Asking,
    /// Killed at once.
    Force,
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

/// A process that survives a server restart: `start_raw` tells a reused pid
/// apart, `boot_id` a reboot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct ProcIdentity {
    /// Process id.
    pub pid: i32,
    /// Process group id.
    pub pgid: i32,
    /// The platform's own process start time.
    pub start_raw: u64,
    /// Which boot it was started in.
    pub boot_id: [u8; 16],
}

/// Where a run is in its life.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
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

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
    /// stop first and killed after the server's grace period.
    pub force: bool,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A close its block's own host has not confirmed yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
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
