//! What changed, and what to listen to.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ask::Ask;
use super::keys::{BlockKey, BlockRef, HostKey, OperationId, RunId, SessionKey, Stamp, TabKey};
use super::names::AskId;
use super::open::{Extra, Kept, Open};
use super::party::Attribution;
use super::record::Block;
use super::run::{Owed, PendingClose, PendingStop};
use super::session::{Session, Tab};
use super::status::{InputLease, LastTyped, SizeOwner, Status, Unseen};
use super::view::{ClientLine, CreatorLine, Down, HostLine, Left, SessionLine};

/// The body of an `EVENT`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Event {
    /// What changed.
    ///
    /// A server sends a kind of change that is not in 2.0.0 only to a client
    /// whose `HELLO.features` names it, and [`Change::Other`] to the rest.
    /// So one this build does not know is a mistake, and the answer to it is
    /// to read again.
    pub change: Open<Change>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One change. A row is given whole, as it now is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Change {
    /// Events were dropped. Read again. The server says so even when nothing
    /// else follows, because nobody could tell otherwise.
    Missed,
    /// Something this client did not say it knows. Take the number and do
    /// nothing else: what the client can show is as it was.
    Other,
    /// A session was made or changed.
    Session(Box<Session>),
    /// A session is gone. How its last blocks went comes before this, in the same change.
    SessionGone,
    /// A line of the host's list of sessions was added or changed. Sent with
    /// the host's own lists, beside what those who watch the session get.
    Line(Box<Kept<SessionLine>>),
    /// A line of the host's list of sessions is gone.
    LineGone(SessionOn),
    /// A tab was made or changed.
    Tab(Box<Tab>),
    /// A tab is gone.
    TabGone {
        /// The tab.
        tab: TabKey,
    },
    /// A block was made or changed, or came into the session. This is only
    /// what is stored. Everything else [`super::BlockView`] has of it, the
    /// server sends next, each as if it had just changed; until then it has
    /// none. So a [`Self::Finished`] can be of long ago: go by its time.
    Block(Box<Block>),
    /// A block left the session, or is gone.
    BlockGone {
        /// The block.
        block: BlockKey,
        /// What to add to [`super::SessionView::left`], before the oldest
        /// over its limit goes. Absent: only this client no longer sees it.
        ///
        /// Blocks that leave together come in the order they are added there.
        ///
        /// One with the same block and the same `at` as an entry there takes
        /// its place instead. The server sends that when the creator says
        /// "not shared" afterwards, and the name must go.
        left: Option<Box<Kept<Left>>>,
    },
    /// Something is closing and can still be undone.
    Closing(Box<PendingClose>),
    /// A close landed or was undone.
    ClosingOver {
        /// The close.
        close: OperationId,
        /// Whether it was undone.
        undone: bool,
    },
    /// Another host must still be told of a close.
    Owed(Owed),
    /// It has been.
    OwedSettled {
        /// The host.
        host: HostKey,
        /// The block closed there.
        block: BlockKey,
        /// The close.
        close: OperationId,
    },
    /// A run must still end, though its block is gone.
    Ending(Box<PendingStop>),
    /// It has.
    EndingOver {
        /// The block it ran.
        block: BlockKey,
        /// The run.
        run: RunId,
    },
    /// What a block says about itself changed.
    Status {
        /// The block.
        block: BlockKey,
        /// Its status now.
        status: Kept<Status>,
    },
    /// A block asks something, or changed a question.
    Ask {
        /// The block.
        block: BlockKey,
        /// The question.
        ask: Box<Ask>,
    },
    /// A question no longer waits.
    AskOver {
        /// The block.
        block: BlockKey,
        /// The question.
        ask: AskId,
    },
    /// What the person at this client has not seen in a block changed. It
    /// goes to that person's clients, and [`Self::Other`] with the same
    /// number to everyone else's.
    Unseen {
        /// The block.
        block: BlockKey,
        /// What it is now. Absent: nothing.
        unseen: Option<Kept<Unseen>>,
    },
    /// A block finished what it was asked.
    Finished {
        /// The block.
        block: BlockKey,
        /// When.
        at: Stamp,
    },
    /// Who sizes a block changed, or its size did.
    Size {
        /// The block.
        block: BlockKey,
        /// Who does now.
        size: Kept<SizeOwner>,
    },
    /// Who may type into a block changed.
    Lease {
        /// The block.
        block: BlockKey,
        /// Who alone may. Absent: anyone allowed to.
        lease: Option<Kept<InputLease>>,
    },
    /// Another client types into a block than before. It goes to a client that
    /// names [`TYPED`](super::TYPED), and [`Self::Other`] to the rest.
    Typed {
        /// The block.
        block: BlockKey,
        /// Who.
        typed: Kept<LastTyped>,
    },
    /// A block went down or came back.
    Down {
        /// The block.
        block: BlockKey,
        /// Why it can't be used. Absent: it can.
        down: Option<Kept<Down>>,
    },
    /// A creator reported something of its own. The message carries the
    /// body beside this.
    Custom {
        /// The block.
        block: BlockKey,
        /// The event's declared name.
        name: String,
    },
    /// A linked host changed.
    Host(Kept<HostLine>),
    /// A host is no longer linked.
    HostGone {
        /// The host.
        host: HostKey,
    },
    /// A client connected, or shows something else.
    Client(Kept<ClientLine>),
    /// A client left.
    ClientGone {
        /// Its number.
        client: u32,
    },
    /// A creator registered, went down or came back.
    Creator(Box<Kept<CreatorLine>>),
    /// Someone asks this client to show a block.
    Show {
        /// The block.
        block: BlockRef,
        /// Who asks.
        by: Kept<Attribution>,
    },
    /// A value kept for a plugin changed.
    Data {
        /// What it belongs to.
        at: DataAt,
        /// Its key.
        key: String,
        /// Its revision, or absent when it was removed.
        revision: Option<u64>,
    },
}

/// What a person has looked at, elsewhere than on a screen that shows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Looked {
    /// Each block, and how far.
    pub blocks: Vec<LookedAt>,
}

/// How far a person has seen one block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LookedAt {
    /// The block.
    pub block: BlockRef,
    /// The `since` of what they saw. Anything later stays unseen.
    pub up_to: Stamp,
}

/// Everything a connection wants to hear of. It replaces what it asked for
/// before.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Subscription {
    /// The host's own lists: sessions, hosts, clients and creators.
    pub host: bool,
    /// Every session on this host, those made later included.
    pub every_session: bool,
    /// These sessions.
    pub sessions: Vec<SessionOn>,
    /// These blocks, wherever they are.
    pub blocks: Vec<BlockRef>,
}

/// A session from anywhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct SessionOn {
    /// The host it is on.
    pub host: HostKey,
    /// The session.
    pub session: SessionKey,
}

/// What a plugin's value belongs to. It goes when that does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DataAt {
    /// The host.
    Host,
    /// A session.
    Session(SessionKey),
    /// A tab.
    Tab(TabKey),
    /// A block.
    Block(BlockKey),
}
