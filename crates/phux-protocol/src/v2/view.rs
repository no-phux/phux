//! What one read returns.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::ask::Ask;
use super::declaration::Declaration;
use super::facts::Facts;
use super::host::open::Opens;
use super::keys::{
    Alias, BlockKey, BlockRef, HostKey, InstanceId, OperationId, RunId, SessionKey, Stamp, TabKey,
};
use super::names::{CreatorName, FlavorName, FlavorRef};
use super::open::{Extra, Kept, Open};
use super::record::Block;
use super::run::{Outcome, Owed, PendingClose, PendingStop};
use super::session::{Session, Tab};
use super::status::{ClientRef, InputLease, LastTyped, SizeOwner, Status, Unseen};

/// A host: its sessions, the hosts it is linked to, who is connected and
/// what has yet to end.
///
/// A client from which anything is hidden gets the sessions it may see. All
/// the other lists are empty for it, and stay so.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HostView {
    /// The host.
    pub host: HostKey,
    /// Its server process. When it changes, `live` starts again.
    pub server: InstanceId,
    /// What the host is called.
    pub name: String,
    /// The session that takes in what names no other.
    pub intake: SessionKey,
    /// The name of the session for whoever names none, when the config there
    /// names one. It may not be there yet: a `SESSION_ENSURE` without a name makes
    /// it. Absent: the one shown last. Only the answer to `HOST_READ` says it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opens: Option<String>,
    /// Rises with every change to anything here.
    pub live: u64,
    /// Every session, those of linked hosts included.
    pub sessions: Vec<Kept<SessionLine>>,
    /// Every linked host.
    pub hosts: Vec<Kept<HostLine>>,
    /// Every connected client.
    pub clients: Vec<Kept<ClientLine>>,
    /// Closes another host has not confirmed.
    pub owed: Vec<Owed>,
    /// Runs here that must still end, though their blocks are gone.
    pub stops: Vec<PendingStop>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One session in a list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionLine {
    /// The host it is on.
    pub host: HostKey,
    /// The session.
    pub session: Session,
    /// How many blocks it has. This and the counts below are of those this
    /// client can see.
    pub blocks: u32,
    /// How many of them wait for a person.
    pub needs_you: u32,
    /// How many finished or asked for attention without the person at this
    /// client having looked. Plain output does not count.
    #[serde(default)]
    pub unseen: u32,
    /// When this person was last shown it, on whichever client. The latest one
    /// is where they come back to when they name none. Absent: never. Only the
    /// answer to `HOST_READ` says it, not a change.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shown_at: Option<Stamp>,
}

/// One linked host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct HostLine {
    /// The host.
    pub host: HostKey,
    /// What it is called here. Only a label.
    pub name: String,
    /// How the link is.
    pub link: Open<Link>,
    /// More about that, for a person.
    pub note: Option<String>,
}

/// How a link to another host is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Link {
    /// It works.
    Up,
    /// The host can't be reached. Its blocks stay where they are.
    Unreachable,
    /// It speaks another protocol version.
    NeedsUpdate,
    /// The machine at that address is not the one that was there before.
    DifferentHost,
}

/// One connected client and what it last said it shows. What it left out is
/// not known.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ClientLine {
    /// The client.
    pub client: Kept<ClientRef>,
    /// The device it says it runs on.
    pub platform: Option<String>,
    /// The session it shows.
    pub session: Option<SessionKey>,
    /// The tab it shows.
    pub tab: Option<TabKey>,
    /// The block that has its keyboard.
    pub block: Option<BlockRef>,
    /// Whether that block fills its screen.
    pub zoomed: Option<bool>,
    /// What the person at it can do there, of the words in its `HELLO`'s
    /// `features` that this server knows: [`OPEN_LINK`](super::OPEN_LINK).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub features: Vec<String>,
}

/// A whole session in one read.
///
/// Every block it lists is either in exactly one stack of one tab or
/// detached. One that is over the limit of a record comes in parts, all with
/// the same `view`, `live` and `server`: each has some of the blocks, and
/// the first has the rest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct SessionView {
    /// The host it is on.
    pub host: HostKey,
    /// That host's server process. When it changes, `live` starts again.
    pub server: InstanceId,
    /// Rises with every stored change to what this returns.
    pub view: u64,
    /// Rises with every change to the rest of it.
    pub live: u64,
    /// The session.
    pub session: Session,
    /// Its tabs, in the session's order.
    pub tabs: Vec<Tab>,
    /// Its blocks.
    pub blocks: Vec<BlockView>,
    /// Closes that can still be undone.
    pub closes: Vec<PendingClose>,
    /// The last [`MAX_LEFT`] blocks that left it, the oldest first. Not
    /// stored: another server process starts with none.
    #[serde(default)]
    pub left: Vec<Kept<Left>>,
    /// Where this person was last in it. Only in the answer to `SESSION_READ`:
    /// no change says it, and nobody is told of another person.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_shown: Option<Shown>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A tab that a person was shown, and the block in it that had the keyboard.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Shown {
    /// It is still in that session.
    pub tab: TabKey,
    /// Absent when that one is no longer in the tab.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block: Option<BlockKey>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Most entries in [`SessionView::left`].
pub const MAX_LEFT: usize = 32;

/// Stands wherever a record names a block this client can't see.
///
/// That can be what a block is bound to or who opened it. It is the same for
/// every such block, no block has it, and a name beside it is left out. In a
/// [`super::BlockRef`] the host is all zeros too.
pub const HIDDEN_BLOCK: BlockKey = BlockKey::from_bytes([0; 16]);

/// A block that left a session, and why. A client that was away finds out
/// from it what it missed.
///
/// A viewer gets only those it could see when they left.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Left {
    /// The block.
    pub block: BlockKey,
    /// The name it had. Absent also when its creator no longer shares it,
    /// said before or after it left: nothing may tell what that was called.
    pub name: Option<String>,
    /// The creator and preset that made it.
    pub made_by: Kept<FlavorRef>,
    /// Whether it could be told things ([`Facts::converses`]).
    pub converses: bool,
    /// When it left.
    pub at: Stamp,
    /// Why.
    pub why: Open<LeftWhy>,
}

/// Why a block left a session.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LeftWhy {
    /// Someone closed it, or what held it.
    Closed,
    /// Its run ended, and it was not to be kept.
    Ended {
        /// How.
        outcome: Open<Outcome>,
    },
    /// Its creator took it back.
    Withdrawn,
    /// It is in another session now.
    Moved {
        /// That session. Absent when this viewer can't see it.
        to: Option<SessionKey>,
    },
    /// It is no longer shown here, and goes on where it runs.
    Unshown,
    /// Another block took its spot.
    Replaced,
}

/// One block: what is stored, and what is true now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct BlockView {
    /// What is stored.
    pub block: Block,
    /// Why it can't be used now, if it can't.
    pub down: Option<Kept<Down>>,
    /// What its creator last said about it.
    pub status: Option<Kept<Status>>,
    /// Who sizes it. Absent when it has no size.
    pub size: Option<Kept<SizeOwner>>,
    /// Who alone may type into it.
    pub lease: Option<Kept<InputLease>>,
    /// Its open questions.
    pub asks: Vec<Ask>,
    /// What the person at this client has not seen yet. Absent: nothing.
    pub unseen: Option<Kept<Unseen>>,
    /// When it last finished what it was asked, whether or not anyone was
    /// looking. Only the server sees every step, so only it can say. What a
    /// creator says first after a server restart is not a finish.
    pub finished: Option<Stamp>,
    /// Who typed into it last. Only for a viewer from which nothing is hidden.
    /// Absent: nobody did since the server started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub typed: Option<Kept<LastTyped>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// Why a block or its creator can't be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Down {
    /// Why.
    pub why: Open<DownWhy>,
    /// What to tell a person, such as which program to open.
    pub note: Option<String>,
    /// When it is tried again.
    pub again: Option<Stamp>,
}

/// Why something is down.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum DownWhy {
    /// Nothing by that creator's name is known here.
    NotInstalled,
    /// Its creator is not connected.
    CreatorAway,
    /// Its creator fell too far behind.
    Overloaded,
    /// Its host can't be reached.
    HostUnreachable,
}

/// Every creator the server knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CreatorList {
    /// They, by name.
    pub creators: Vec<Kept<CreatorLine>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One creator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct CreatorLine {
    /// Its name.
    pub name: CreatorName,
    /// What it last declared. Absent if it never has.
    pub declared: Option<Declaration>,
    /// Why it can't be used now, if it can't.
    pub down: Option<Kept<Down>>,
    /// How many blocks it has.
    pub blocks: u32,
    /// The addresses and formats that its flavors open. Of several creators that
    /// offer the same, only the one that counts here has it. A server that does
    /// not know who opens what has this on no line.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub opens: Vec<Kept<Opens>>,
}

/// What a flavor name can mean on this host. The message carries each one's
/// options beside this, in the same order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FlavorList {
    /// Every match.
    pub flavors: Vec<Kept<FlavorLine>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One flavor, exactly enough to make a block with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct FlavorLine {
    /// Its exact name.
    pub made_by: Kept<FlavorRef>,
    /// Other names people may use for it.
    pub other_names: Vec<FlavorName>,
    /// What a person reads.
    pub title: String,
    /// What phux must know about its blocks.
    pub facts: Kept<Facts>,
    /// Whether it is the one meant when the name alone matches several.
    pub default: bool,
}

/// What words such as `right`, `@7` or `%tests` mean now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Matches {
    /// Every block they could mean. More than one, and nothing is guessed.
    pub blocks: Vec<Kept<Match>>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// One block in a list of matches.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Match {
    /// The block.
    pub block: BlockRef,
    /// Its short number on the host that was asked.
    pub alias: Alias,
    /// Its name.
    pub name: Option<String>,
    /// Its session.
    pub session: SessionKey,
    /// The creator and preset that made it.
    pub made_by: Kept<FlavorRef>,
}

/// What a request did.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Applied {
    /// The request.
    pub operation: OperationId,
    /// Whether it was done before, and this is the first answer again.
    pub again: bool,
    /// The blocks it made or found, in the order it named them.
    pub blocks: Vec<Kept<Made>>,
    /// The tabs it made.
    pub tabs: Vec<TabKey>,
    /// The session it made or found.
    pub session: Option<SessionKey>,
    /// The `view` of every session it changed, after it.
    pub views: Vec<Kept<ViewAt>>,
    /// The close it asked for, while that can still be undone.
    pub closing: Option<Kept<Closing>>,
    /// Whether it was a close. Only `RECEIPT_READ` says so.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub is_close: Option<bool>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}

/// A close that can still be undone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Closing {
    /// What [`super::Op::UndoClose`] names. It is an earlier request's when
    /// the same thing was closing already.
    pub close: OperationId,
    /// When it lands.
    pub until: Stamp,
}

/// One block a request made.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Made {
    /// The block.
    pub block: BlockRef,
    /// Its short number.
    pub alias: Alias,
    /// Its run, if it was started.
    pub run: Option<RunId>,
}

/// A session's `view` number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ViewAt {
    /// The session.
    pub session: SessionKey,
    /// The number.
    pub view: u64,
}

/// Why a request was refused, for a program. `ERROR.message` says it to a
/// person.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Refusal {
    /// A stable word, such as `tab_locked` or `several_match`. More are
    /// added; one not known is still a refusal.
    pub reason: String,
    /// Everything that was wrong, when there are several things.
    pub why: Vec<String>,
    /// The blocks in the way, or that it could have meant.
    pub blocks: Vec<BlockRef>,
    /// The tabs in the way.
    pub tabs: Vec<TabKey>,
    /// Who holds what was asked for.
    pub held_by: Option<Kept<ClientRef>>,
    /// When trying the same thing again may work.
    pub again_in_ms: Option<u32>,
    /// Fields this build does not know.
    #[serde(flatten)]
    pub extra: Extra,
}
