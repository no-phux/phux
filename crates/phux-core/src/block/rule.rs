//! The rules a [`super::Model`]'s records keep, and how one that is broken
//! is named.

use thiserror::Error;

use super::HostKey;
use super::ids::Alias;
use super::layout::MAX_LAYOUT_DEPTH;
use super::names::{CreatorName, ExternalId};
use super::record::MAX_BOUND_DEPTH;
use crate::keys::{BlockKey, OperationId, RunId, SessionKey, TabKey};
use crate::session::MAX_NAME_BYTES;

/// A record that breaks a rule: the one to repair or set aside.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{record}: {rule}")]
pub struct Broken {
    /// Which record.
    pub record: Record,
    /// The rule it breaks.
    pub rule: Rule,
}

/// Names one stored record.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Error)]
pub enum Record {
    /// The host's own row.
    #[error("host")]
    Host,
    /// A session.
    #[error("session {0}")]
    Session(SessionKey),
    /// A tab.
    #[error("tab {0}")]
    Tab(TabKey),
    /// A block.
    #[error("block {0}")]
    Block(BlockKey),
    /// A close that can still be undone.
    #[error("close {0}")]
    Close(OperationId),
    /// A close another host has not confirmed.
    #[error("close owed to host {host} for block {block}")]
    Owed {
        /// The host.
        host: HostKey,
        /// The block.
        block: BlockKey,
    },
    /// A run that must end and whose block is gone.
    #[error("stop of block {block} run {run}")]
    Stop {
        /// The block it ran.
        block: BlockKey,
        /// The run.
        run: RunId,
    },
    /// Another host. Not a row that is loaded: what a permission to open
    /// something there is about.
    #[error("host {0}")]
    OtherHost(HostKey),
    /// The first answer to a request.
    #[error("receipt {0}")]
    Receipt(OperationId),
    /// A creator's own id.
    #[error("{creator} id {id}")]
    External {
        /// The creator.
        creator: CreatorName,
        /// Its id.
        id: ExternalId,
    },
}

/// A rule a record breaks.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Error)]
pub enum Rule {
    /// Another record has the same key.
    #[error("is stored twice")]
    StoredTwice,
    /// Revision zero names no committed record.
    #[error("has revision zero")]
    RevisionZero,
    /// A name is blank, too long, or holds a control character.
    #[error("has a name that is blank, over {MAX_NAME_BYTES} bytes or unprintable")]
    BadName,

    /// The host's intake session is missing.
    #[error("intake session {0} is missing")]
    IntakeMissing(SessionKey),
    /// The intake session is ephemeral.
    #[error("is the intake session but ends when empty")]
    IntakeEphemeral,
    /// Another session has the same name.
    #[error("has the name of session {0}")]
    NameTaken(SessionKey),
    /// The session's order names a tab that does not exist or belongs to
    /// another session.
    #[error("orders tab {0}, which is not its own")]
    OrdersOtherTab(TabKey),
    /// The session's order names a tab more than once.
    #[error("orders tab {0} twice")]
    OrdersTabTwice(TabKey),
    /// An ephemeral session holds nothing that keeps it alive.
    #[error("ends when empty, and is empty")]
    EphemeralEmpty,

    /// The tab's or block's session does not exist.
    #[error("belongs to missing session {0}")]
    NoSession(SessionKey),
    /// The tab's session does not order it.
    #[error("is not in its session's order")]
    NotOrdered,
    /// The tab nests too deep.
    #[error("nests past {MAX_LAYOUT_DEPTH} levels")]
    TooDeep,
    /// The tab holds a block that does not exist.
    #[error("holds missing block {0}")]
    HoldsMissing(BlockKey),
    /// The tab holds a block of another session.
    #[error("holds block {0} of another session")]
    HoldsForeign(BlockKey),

    /// The block is in more than one spot.
    #[error("is in more than one spot, first in tab {0}")]
    PlacedTwice(TabKey),
    /// The block is in a tab and also marked as in none.
    #[error("is in tab {0} but marked detached")]
    PlacedAndDetached(TabKey),
    /// The block is in no tab, and nothing says why.
    #[error("has no place and no reason")]
    NoPlace,
    /// The block is shown with one that has no spot to offer it: a missing
    /// block, one of another session, or one shown with it in turn.
    #[error("is shown with block {0}, which has no spot for it")]
    ShownNowhere(BlockKey),
    /// The block has nothing to show but is in a tab.
    #[error("cannot be placed but is in tab {0}")]
    NotPlaceable(TabKey),
    /// Another block has the same alias.
    #[error("has the alias of block {0}")]
    AliasTaken(BlockKey),
    /// The block's alias could be given out again.
    #[error("has alias {0}, which is not below the next one")]
    AliasNotSpent(Alias),
    /// The block says it is on another host but names this one.
    #[error("is on this host but recorded as remote")]
    HomeIsHere,
    /// The block runs here but is marked as borrowed from another host.
    #[error("runs here but is marked as borrowed")]
    BorrowedHere,
    /// The block exists only bound to another, and is bound to none.
    #[error("must be bound to a block and is not")]
    Unbound,
    /// The block it is bound to does not exist.
    #[error("is bound to missing block {0}")]
    BoundToMissing(BlockKey),
    /// The block it is bound to takes no bound blocks. One that waits to be
    /// matched never does: it goes when the real one takes its spot.
    #[error("is bound to block {0}, which takes none")]
    BoundToUnfit(BlockKey),
    /// The block it is bound to is in another session or on another host.
    #[error("is not in the session and on the host of block {0} it is bound to")]
    BoundApart(BlockKey),
    /// The block is bound to itself, through others or not.
    #[error("is bound to itself")]
    BoundLoop,
    /// The block is bound to one that is bound to another, and so on too far.
    #[error("is bound more than {MAX_BOUND_DEPTH} deep")]
    BoundTooDeep,
    /// The block works for itself, through others or not.
    #[error("acts for itself")]
    ActsForLoop,
    /// The creator's own id for the block belongs to another block.
    #[error("has the creator id of block {0}")]
    ExternalTaken(BlockKey),
    /// The creator's own id for the block is not recorded.
    #[error("has a creator id that is not recorded")]
    ExternalNotRecorded,
    /// Run zero names no run.
    #[error("has run zero")]
    RunZero,
    /// The run's state, its end and its outcome contradict each other.
    #[error("has a run whose state, end and outcome disagree")]
    RunDisagrees,

    /// The creator id names a block that does not carry it.
    #[error("names block {0}, which does not carry it")]
    ExternalElsewhere(BlockKey),
    /// The creator id is marked as closed by a person, and its block is here.
    #[error("is marked closed, and block {0} is still here")]
    ExternalNotClosed(BlockKey),
    /// The creator id is marked as having left, and its block is here.
    #[error("is marked as gone, and block {0} is still here")]
    ExternalNotLeft(BlockKey),
    /// The close names something that does not exist.
    #[error("closes something that does not exist")]
    ClosesMissing,
    /// The close names the intake session.
    #[error("closes the intake session")]
    ClosesIntake,
    /// A close is owed to this host.
    #[error("is owed to this host itself")]
    OwedHere,
    /// A close is owed for a block that has not left this host's records.
    #[error("is owed for a block still recorded here")]
    OwedButHere,
    /// A stop is pending for a run its block still has.
    #[error("is pending for a run its block still has")]
    StopButHere,
    /// A stop is pending for a run that is over.
    #[error("is pending for a run that is over")]
    StopOver,
}
