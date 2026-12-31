//! Between a protocol and the rest of this module.

use phux_core::block::{
    Block, BlockKey, FlavorRef, HostKey, Open, Outcome, PendingClose, Session, Tab, TabKey,
};
use phux_core::{InstanceId, OperationId, SessionKey, Stamp};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use super::ask::{Ask, AskAnswer};
use super::live::{Down, InputLease, LastTyped, Live, SizeOwner, Status, Unseen};
use super::request::Request;

/// What a client asks of whatever connects it to a server.
///
/// One type per protocol. Its other half turns what the server sends into
/// [`Read`]s and [`Update`]s for a [`super::Mirror`].
pub trait Port {
    /// Why a request could not be sent.
    type Error;

    /// Which of the rules that changed with 2.0 this server keeps. Client
    /// code asks this and never for a version.
    fn rules(&self) -> Rules;

    /// This client's number among those connected, to tell itself from its
    /// other windows ([`Live::sized_by`]). `None` when the server gave none.
    fn client(&self) -> Option<u32>;

    /// Send one request. What became of it arrives as an
    /// [`Outcome`](super::Outcome), and what it changed as an [`Update`], in
    /// either order.
    ///
    /// Sending it again with the same `operation` does nothing twice.
    ///
    /// # Errors
    ///
    /// When it could not be sent. Then nothing happened.
    fn send(&mut self, operation: OperationId, request: &Request) -> Result<(), Self::Error>;

    /// Answer a block's question. What became of that arrives as an
    /// [`Outcome`](super::Outcome) too. An answer whose outcome is unknown is
    /// never sent again.
    ///
    /// # Errors
    ///
    /// When it could not be sent. Then nothing happened.
    fn answer(&mut self, operation: OperationId, answer: &AskAnswer) -> Result<(), Self::Error>;

    /// Say what this client shows ([`super::Own::showing`]), whenever that
    /// changed. Looking clears [`Live::unseen`] on every device of the same
    /// person, and others can see who looks where.
    ///
    /// # Errors
    ///
    /// When it could not be sent.
    fn showing(&mut self, showing: &Showing) -> Result<(), Self::Error>;

    /// Clear [`Live::unseen`] of blocks that are not shown, as "mark as read"
    /// does. Each with the [`super::Unseen::since`] that was read, so that
    /// what happened after it stays.
    ///
    /// # Errors
    ///
    /// When it could not be sent.
    fn seen(&mut self, blocks: &[(BlockKey, Stamp)]) -> Result<(), Self::Error>;
}

/// Rules that depend on the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Rules {
    /// Moving a divider moves it for everyone. Otherwise a client keeps its
    /// own ([`super::Own::set_divider`]) and sends nothing.
    pub shared_dividers: bool,
    /// One client at a time sizes a block. Otherwise the last to resize does.
    pub one_size_owner: bool,
}

/// What one client shows, for the server to know.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Showing {
    /// The session.
    pub session: SessionKey,
    /// The tab.
    pub tab: Option<TabKey>,
    /// The block with the keyboard.
    pub block: Option<BlockKey>,
    /// Whether one spot fills the tab.
    pub zoomed: bool,
    /// Every block a person at this client can see now. Empty while the app
    /// is in the background or the screen is off.
    pub visible: Vec<BlockKey>,
}

/// A whole session, as one read returned it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Read {
    /// The host it is on.
    pub host: HostKey,
    /// That host's server process.
    pub server: InstanceId,
    /// How many stored changes it includes.
    pub view: u64,
    /// How many other changes it includes, counted by that server process.
    pub live: u64,
    /// The session.
    pub session: Session,
    /// Its tabs.
    pub tabs: Vec<Tab>,
    /// Its blocks.
    pub blocks: Vec<BlockRead>,
    /// Closes that can still be undone.
    pub closes: Vec<PendingClose>,
    /// The blocks that left it last, the oldest first: at most
    /// [`super::MOST_LEFT`].
    pub left: Vec<Left>,
}

/// A block that is no longer in the session, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Left {
    /// The block it was.
    pub block: BlockKey,
    /// Its name, if someone gave it one and its creator still shares it. Say
    /// who made it otherwise.
    pub name: Option<String>,
    /// Who made it.
    pub made_by: FlavorRef,
    /// Whether it could be told things and could ask.
    pub converses: bool,
    /// When.
    pub at: Stamp,
    /// Why.
    pub why: Open<LeftWhy>,
}

impl Left {
    /// Whether `other` is about the same block leaving the same time.
    pub(super) fn is_same(&self, other: &Self) -> bool {
        (self.block, self.at) == (other.block, other.at)
    }
}

/// Why a block left a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeftWhy {
    /// Someone closed it.
    Closed,
    /// It ended, and nothing keeps its record.
    Ended {
        /// How.
        outcome: Open<Outcome>,
    },
    /// Its creator took it back.
    Withdrawn,
    /// It is in another session now.
    Moved {
        /// That one. Absent when this client can't see it.
        to: Option<SessionKey>,
    },
    /// It was only shown here and goes on where it lives.
    Unshown,
    /// Another block took its spot.
    Replaced,
}

/// One block of a [`Read`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockRead {
    /// What is stored.
    pub block: Block,
    /// What is true now.
    pub live: Live,
}

/// Two parts of a read that are not of the same one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("a part of another read")]
pub struct Torn;

impl Read {
    /// Add the next part of a read that came in several.
    ///
    /// # Errors
    ///
    /// [`Torn`] when `part` is of another moment, process or session.
    pub fn join(&mut self, part: Self) -> Result<(), Torn> {
        let moment = |read: &Self| {
            let session = read.session.key;
            (read.host, read.server, read.view, read.live, session)
        };
        if moment(self) != moment(&part) {
            return Err(Torn);
        }
        self.tabs.extend(part.tabs);
        self.blocks.extend(part.blocks);
        self.closes.extend(part.closes);
        Ok(())
    }
}

/// Everything that changed at once.
///
/// One committed request may move a block from one tab to another, which
/// changes two tabs and the block. An adapter hands on all of it together:
/// in between, the block is in no tab or in two.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Update {
    /// The server process that sent it.
    pub server: InstanceId,
    /// Where it comes in the order of changes.
    pub at: At,
    /// What changed. The order means nothing, with one exception: several
    /// [`Change::Left`] stand as the server sent them, which is their order in
    /// [`Read::left`]. Empty when it was nothing this module keeps, or a kind
    /// of change the server knows this client can't use.
    pub changes: Vec<Change>,
}

/// The number an [`Update`] raises. Each rises by one, and a gap means that
/// one was missed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum At {
    /// [`Read::view`], for what is stored.
    View(u64),
    /// [`Read::live`], for everything else.
    Live(u64),
}

/// One thing that changed. A record is given whole, as it now is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Change {
    /// The session itself, the order of its tabs included.
    Session(Box<Session>),
    /// The session is gone.
    SessionGone,
    /// A tab was made or changed.
    Tab(Box<Tab>),
    /// A tab is gone, or went to another session.
    TabGone(TabKey),
    /// A block was made or changed, or came into the session.
    ///
    /// One that came in has a default [`Live`] until the updates after this
    /// one say more.
    Block(Box<Block>),
    /// A block is gone, or went to another session.
    BlockGone(BlockKey),
    /// Why one is gone. Beside [`Self::BlockGone`], unless it only is no
    /// longer shown to this client. Said again, it takes the place of what was
    /// said before: a creator may take back a name later.
    Left(Box<Left>),
    /// Something is closing and can still be undone.
    Closing(Box<PendingClose>),
    /// A close landed or was undone.
    ClosingOver(OperationId),
    /// What a block says about itself.
    Status(BlockKey, Option<Status>),
    /// A block asks something, or changed a question.
    Ask(BlockKey, Box<Ask>),
    /// A question no longer waits.
    AskOver(BlockKey, String),
    /// A block finished what it was asked.
    Finished(BlockKey, Stamp),
    /// What this person has not seen of a block. Absent: nothing.
    Unseen(BlockKey, Option<Unseen>),
    /// Who sizes a block, or its size.
    Size(BlockKey, Option<SizeOwner>),
    /// Who alone may type into a block.
    Lease(BlockKey, Option<InputLease>),
    /// Another client types into a block.
    Typed(BlockKey, LastTyped),
    /// A block went down or came back.
    Down(BlockKey, Option<Down>),
    /// A change that could not be read. Only a new read can tell what it did.
    /// A server does not send a new kind of change to a client that did not
    /// say it knows it, so this is a fault and not a sign of age.
    Unknown,
}
