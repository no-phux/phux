//! What a request comes back with: everything to commit, or why not.

use std::sync::Arc;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::undo::Undo;
use super::{BlockRef, HostKey};
use crate::activation::{ProcIdentity, Stamp};
use crate::actor::{Actor, Verb};
use crate::block::layout::LayoutError;
use crate::block::names::{CreatorName, ExternalId};
use crate::block::open::{Kept, Open};
use crate::block::record::{Block, Place};
use crate::block::request::Op;
use crate::block::rule::{Broken, Record};
use crate::block::run::{CloseTarget, Outcome, Owed, PendingClose, PendingStop, Run, RunState};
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
    /// Write a block.
    PutBlock(Arc<Block>),
    /// Store the options that came beside the request for this block, in
    /// place of any it had. The digest is theirs. A block written without
    /// this keeps the options it has.
    PutOptions(BlockKey, [u8; 32]),
    /// Store the saved state that came beside the request. The digest is its.
    PutSaved(BlockKey, [u8; 32]),
    /// Forget a block's saved state, if it had any.
    DropSaved(BlockKey),
    /// Remove a block, its options, its saved state and its past runs. A
    /// [`Self::PastRun`] for it in the same transition comes later and stays:
    /// how something ended that its creator took back. Nothing else removes
    /// that one, so a store needs an age limit for it.
    DropBlock(BlockKey),
    /// A block that was gone is back under its key: forget that it went.
    DropTombstone(BlockKey),
    /// Write a close that can still be undone.
    PutClose(Arc<PendingClose>),
    /// Remove one: undone, landed or pointless.
    DropClose(OperationId),
    /// Write a close another host must be told.
    PutOwed(Arc<Owed>),
    /// Remove one: it was told.
    DropOwed(HostKey, BlockKey),
    /// Write a run that must end and whose block is gone.
    PutStop(Arc<PendingStop>),
    /// Remove one: it ended.
    DropStop(BlockKey, RunId),
    /// Rewrite a receipt, without a name its creator took back.
    PutReceipt(Arc<Receipt>),
    /// Write what a creator's own id names.
    PutExternal(Arc<External>),
    /// Forget what a creator's own id named ([`Op::ForgetIds`]).
    DropExternal(CreatorName, ExternalId),
    /// Keep a run that another replaced on its block.
    PastRun(BlockKey, Arc<Kept<Run>>),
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
    /// A block's run changed state. Also said when its block goes with it, or
    /// was gone already: nothing else says how that ended.
    RunChanged {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// Its new state.
        state: RunState,
        /// How it ended, once it has. Also one this build does not know.
        outcome: Option<Open<Outcome>>,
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
    /// Its creator took it back.
    Withdrawn,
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
    /// needed, and there is a [`PendingStop`] until the end is reported. What
    /// does not stop within the server's grace period is killed: nothing goes
    /// on unseen.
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
        /// The close to name when it is confirmed ([`Op::OwedSettled`]).
        close: OperationId,
        /// Kill it there at once, without asking first.
        force: bool,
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
    /// The host that passed it on, if one did.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<HostKey>,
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
    #[error("not allowed to {} {on}{}", doing(*verb), because(*bound_to))]
    Unauthorized {
        /// What it takes.
        verb: Verb,
        /// The record.
        on: Record,
        /// The block it is bound to, when that is why the request involves
        /// it.
        bound_to: Option<BlockKey>,
    },
    /// Only the server or the block's own creator, as it is registered now,
    /// may report this.
    #[error("only the server or the block's own creator, as registered now, may say this")]
    NotTheOwner,
    /// Another registration of the same creator, live like the caller's, has
    /// the block's run. It is never taken over silently: that one must let go
    /// or go away first.
    #[error(
        "block {block} is held by another connection of its creator, registration {generation}"
    )]
    HeldElsewhere {
        /// The block.
        block: BlockKey,
        /// The registration that has it.
        generation: CreatorGeneration,
    },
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
    /// The name means something else where a target is named, as `right` and
    /// `@7` do.
    #[error("{0:?} means something else to a command, so no session can be called that")]
    NameReserved(String),
    /// The caller asked to close only what has stopped, and this has not.
    #[error("block {0} may still be running")]
    StillRunning(BlockKey),
    /// Nobody holds the block's last run and it may still be going, so
    /// another can't start beside it.
    #[error(
        "block {0} may still be running where nobody here can see it; close it, or wait for \
         its creator to come back"
    )]
    Uncertain(BlockKey),
    /// The block's creator said it can't be started again.
    #[error("block {0} can't be started again")]
    OnlyOnce(BlockKey),
    /// The creator is not registered, so nothing can start.
    #[error(
        "{0} is not here to start it. Start the program that makes it on the computer of this server"
    )]
    CreatorAway(CreatorName),
    /// Someone closed what this creator announces, so it stays closed until
    /// someone opens it again.
    #[error("someone closed block {block} here; it comes back when someone opens it")]
    ClosedHere {
        /// The block it was.
        block: BlockKey,
        /// When.
        at: Stamp,
    },
    /// The key belongs to a block that is recorded here.
    #[error("block {0} is already here")]
    AlreadyHere(BlockKey),
    /// The creator's own id for a new block names a different block, here or
    /// gone.
    #[error("its creator's id already means block {0}")]
    IdTaken(BlockKey),
    /// Every block in the tab is closing or stopping, so there is nothing a
    /// lock could keep.
    #[error("everything in tab {0} is closing or stopping")]
    NothingToLock(TabKey),
    /// The block would be shown again while its host is still owed its
    /// close.
    #[error("block {0} is being closed on its host")]
    CloseOwed(BlockKey),
    /// The block and the one it is bound to can't be parted, and one of them
    /// has a spot of its own in the way.
    #[error(
        "blocks {block} and {to} belong together and would end up in different sessions; \
         take {block} off screen first, or move them in one tab"
    )]
    Bound {
        /// The block in the way.
        block: BlockKey,
        /// Its other half.
        to: BlockKey,
    },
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
    #[error("the close can still be undone")]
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

const fn doing(verb: Verb) -> &'static str {
    match verb {
        Verb::Observe => "see",
        Verb::Interact => "use",
        Verb::Organize => "change",
        Verb::Create => "open something in",
        Verb::Terminate => "end",
    }
}

fn because(bound_to: Option<BlockKey>) -> String {
    bound_to.map_or_else(String::new, |to| {
        format!(", which is bound to block {to} and goes with it")
    })
}

/// Where a block is, for telling whether it moved.
pub(super) type Spot = (SessionKey, Option<Place>);
