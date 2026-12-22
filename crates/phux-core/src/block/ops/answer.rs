//! What a request comes back with: everything to commit, or why not.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::undo::Undo;
use super::{BlockRef, HostKey};
use crate::activation::{ProcIdentity, Stamp};
use crate::actor::{Actor, Verb};
use crate::block::layout::LayoutError;
use crate::block::names::CreatorName;
use crate::block::record::{Block, Place};
use crate::block::request::Op;
use crate::block::rule::{Broken, Record};
use crate::block::run::{CloseTarget, Outcome, Owed, PendingClose, Run, RunState};
use crate::block::session::{Session, Tab};
use crate::block::{Alias, External};
use crate::keys::{BlockKey, CreatorGeneration, OperationId, Revision, RunId, SessionKey, TabKey};

/// A request that was carried out, or answered again.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// The request.
    pub operation: OperationId,
    /// What to commit, all of it or none. Empty when `replayed`.
    pub transition: Transition,
    /// What to do once it is committed, in order. Empty when `replayed`.
    pub effects: Vec<Effect>,
    /// What the caller gets back.
    pub reply: Reply,
    /// The request was carried out before; this is its first answer.
    pub replayed: bool,
}

/// Everything one request commits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Transition {
    /// Record writes. Every row in them fits [`crate::block::write_row`].
    pub deltas: Vec<Delta>,
    /// What happened, for the journal.
    pub events: Vec<Event>,
    /// The first answer, to keep for retries. Reports have none.
    pub receipt: Option<Receipt>,
}

/// One record write.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Delta {
    /// Write a session.
    PutSession(Arc<Session>),
    /// Remove a session.
    DropSession(SessionKey),
    /// Write a tab.
    PutTab(Arc<Tab>),
    /// Remove a tab.
    DropTab(TabKey),
    /// Write a block. The options a new or restarted one came with go beside
    /// it in the same commit.
    PutBlock(Arc<Block>),
    /// Remove a block, its options and its past runs.
    DropBlock(BlockKey),
    /// Write a close that can still be undone.
    PutClose(Arc<PendingClose>),
    /// Remove one: undone, landed or pointless.
    DropClose(OperationId),
    /// Write a close another host must be told.
    PutOwed(Arc<Owed>),
    /// Remove one: it was told.
    DropOwed(HostKey, BlockKey),
    /// Write what a creator's own id names.
    PutExternal(Arc<External>),
    /// Keep a run that another replaced on its block.
    PastRun(BlockKey, Run),
    /// The next number a block gets.
    NextAlias(Alias),
}

/// Something that happened to the records. A reader that needs their new
/// values takes them from the deltas.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Event {
    /// A session was made.
    SessionMade(SessionKey),
    /// A session ended.
    SessionGone(SessionKey),
    /// A tab was made.
    TabMade(TabKey),
    /// A tab is gone.
    TabGone(TabKey),
    /// A block was made.
    Opened(BlockKey),
    /// A block changed session or place. One event, however it moved.
    Moved(BlockKey),
    /// A block left this host's records.
    Left(BlockKey, Gone),
    /// A block's run changed state.
    RunChanged {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// Its new state.
        state: RunState,
        /// How it ended, once it has.
        outcome: Option<Outcome>,
    },
    /// A close can be undone until then.
    Closing {
        /// The close.
        close: OperationId,
        /// What it closes.
        target: CloseTarget,
        /// When it lands.
        until: Stamp,
    },
    /// A close was undone, or what it closed was placed again.
    CloseUndone(OperationId),
    /// A close landed.
    CloseLanded(OperationId),
}

/// Why a block left this host's records.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Gone {
    /// It was closed.
    Closed,
    /// Its run ended and nothing keeps its record, or the block it was bound
    /// to went that way.
    Ended,
    /// It was only shown here and is not any more. It goes on where it
    /// lives.
    Unshown,
    /// Another block took its spot ([`crate::block::PlaceAt::InsteadOf`]).
    Replaced,
}

/// Work to do after the commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// Start a run. Its options are beside the block's record. The answer is
    /// [`Op::RunStarted`] or [`Op::RunEnded`].
    Start {
        /// The block and the host it runs on.
        block: BlockRef,
        /// The run, recorded as starting.
        run: RunId,
        /// The registration of its creator that must start it. Zero for a
        /// block of another host, which numbers its own.
        generation: CreatorGeneration,
    },
    /// Stop a run. Its block may be gone already, so this carries what is
    /// needed. What does not stop within the server's grace period is
    /// killed: nothing goes on unseen.
    Stop {
        /// The block and the host it runs on.
        block: BlockRef,
        /// Who runs it.
        creator: CreatorName,
        /// The run.
        run: RunId,
        /// The registration that holds it.
        generation: CreatorGeneration,
        /// Its process, for one nobody holds any more.
        proc: Option<ProcIdentity>,
        /// Kill it now, without asking first.
        force: bool,
    },
    /// A close is owed to another host. Tell it now, or when it returns; the
    /// record is [`Delta::PutOwed`].
    Tell {
        /// The host.
        host: HostKey,
        /// The block to close there.
        block: BlockKey,
    },
}

/// What a caller gets back, kept unchanged for a retry.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    /// The session made, found or changed.
    #[serde(default)]
    pub session: Option<SessionKey>,
    /// Tabs made, in order.
    #[serde(default)]
    pub tabs: Vec<TabKey>,
    /// Blocks opened, in the order the request lists them.
    #[serde(default)]
    pub blocks: Vec<Opened>,
    /// The new revision of the record the request names, if it still
    /// exists.
    #[serde(default)]
    pub revision: Option<Revision>,
    /// The close that is under way.
    #[serde(default)]
    pub closing: Option<Closing>,
    /// Whether something was made. [`Op::SessionEnsure`] and a block that
    /// was already open say no.
    #[serde(default)]
    pub made: bool,
}

/// A block a request opened, or found open.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Opened {
    /// Its key.
    pub block: BlockKey,
    /// Its short number.
    pub alias: Alias,
}

/// A close that can still be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Closing {
    /// Names it for [`Op::UndoClose`]. An earlier request's when the same
    /// thing was closing already.
    pub close: OperationId,
    /// When it lands.
    pub until: Stamp,
}

/// The first answer to a request, stored with what it changed.
///
/// It holds the request, never the options a block was opened with: those
/// travel beside it, and the request has only their digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Receipt {
    /// The request.
    pub operation: OperationId,
    /// Who made it.
    pub actor: Actor,
    /// The block that made it, if one did.
    pub block: Option<BlockRef>,
    /// What it asked, compared on a retry.
    pub op: Op,
    /// When it was carried out.
    pub at: Stamp,
    /// Its answer.
    pub reply: Reply,
    /// How to undo it, if it can be.
    pub undo: Option<Undo>,
}

/// Why a request was refused. Nothing changed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum Refusal {
    /// The caller may not do this to one of the records it involves.
    #[error("may not {verb:?} {on}")]
    Unauthorized {
        /// What it takes.
        verb: Verb,
        /// The record.
        on: Record,
    },
    /// Only the server or the block's own creator, as it is registered now,
    /// may report this.
    #[error("only the server or the owning creator may say this")]
    NotTheOwner,
    /// A named record does not exist.
    #[error("{0} does not exist")]
    NotFound(Record),
    /// The record changed since the caller read it.
    #[error("changed: current revision {current}")]
    Conflict {
        /// Its revision now.
        current: Revision,
    },
    /// The named run is not the current one, or not in a state for this.
    #[error("not the current run")]
    Stale {
        /// The current run, if there is one.
        current: Option<RunId>,
    },
    /// The request id was used for a different request, or by someone else.
    #[error("this request id was already used for something else")]
    Reused,
    /// What the request joins or changes is closing.
    #[error("closing; undo the close first")]
    Closing(OperationId),
    /// The request would leave a locked tab with nothing in it.
    #[error("tab {0} is locked; unlock it first")]
    TabLocked(TabKey),
    /// The intake session can't be closed or made to end when empty.
    #[error("the intake session stays")]
    Intake,
    /// Another session has the name.
    #[error("session {0} has this name")]
    NameTaken(SessionKey),
    /// The name is a word that names a place, such as `right`.
    #[error("{0:?} is a reserved word")]
    NameReserved(String),
    /// The caller asked to close only what has stopped, and this has not.
    #[error("block {0} may still be running")]
    StillRunning(BlockKey),
    /// Nobody holds the block's last run and it may still be going, so
    /// another can't start beside it.
    #[error("block {0} was lost and may still be running")]
    Uncertain(BlockKey),
    /// The block's creator said it can't be started again.
    #[error("block {0} can't be started again")]
    OnlyOnce(BlockKey),
    /// The creator is not registered, so nothing can start.
    #[error("{0} is not here to start it")]
    CreatorAway(CreatorName),
    /// Someone closed what this creator announces, so it stays closed until
    /// someone opens it again.
    #[error("closed here at {at:?}")]
    ClosedHere {
        /// The block it was.
        block: BlockKey,
        /// When.
        at: Stamp,
    },
    /// The key belongs to a block that is recorded here.
    #[error("block {0} is already here")]
    AlreadyHere(BlockKey),
    /// The block would be shown again while its host is still owed its
    /// close.
    #[error("block {0} is being closed on its host")]
    CloseOwed(BlockKey),
    /// The block and the one it is bound to can't be parted, and one of them
    /// has a spot of its own in the way.
    #[error("block {0} is bound to one that would leave it behind")]
    Bound(BlockKey),
    /// The request places something by a block that is in no tab.
    #[error("block {0} has no place")]
    NoPlace(BlockKey),
    /// The layout can't take the edit.
    #[error(transparent)]
    Layout(#[from] LayoutError),
    /// A newer build marked the record as needing something this one lacks.
    #[error("{record} needs {need:?}, which this build does not know")]
    TooNew {
        /// The record.
        record: Record,
        /// What it needs.
        need: String,
    },
    /// Undo: the record is not as the request left it.
    #[error("{0} changed since")]
    ChangedSince(Record),
    /// Undo: there is no such request, or it is not one that can be undone.
    #[error("nothing to undo")]
    NothingToUndo,
    /// A close's time is not up.
    #[error("the close lands at {0:?}")]
    TooEarly(Stamp),
    /// The result would break a rule.
    #[error(transparent)]
    Breaks(Broken),
    /// The result could be written but not read again.
    #[error("{record} can't be stored: {why}")]
    Unwritable {
        /// The record.
        record: Record,
        /// What the writer said.
        why: String,
    },
    /// The request contradicts itself.
    #[error("{0}")]
    Invalid(&'static str),
}

/// Where a block is, for telling whether it moved.
pub(super) type Spot = (SessionKey, Option<Place>);
