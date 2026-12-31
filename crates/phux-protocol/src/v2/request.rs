//! The requests that change blocks, tabs and sessions. Each names only what
//! it changes, and none carries a whole layout.
//!
//! These are the ones a peer may send. Core has more: what only the server
//! does has no form here, so no peer can ask for it, and what a creator
//! reports about its runs has messages of its own
//! ([`super::creator`]).

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::keys::{BlockKey, BlockRef, HostKey, OperationId, Revision, RunId, SessionKey, TabKey};
use super::layout::{LayoutNode, Share, Side};
use super::names::{ExternalId, FlavorRef, TagName};
use super::party::{Reach, Role};
use super::record::{Notices, OnEnd, Why};
use super::run::CloseTarget;
use super::session::{Attrs, SessionLifetime};

/// Where to put a block. A share left out is [`Share::HALF`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceAt {
    /// In a tab of its own.
    NewTab {
        /// The session.
        session: SessionKey,
        /// Where in its order; the end if left out.
        index: Option<u16>,
        /// The tab's name.
        name: Option<String>,
    },
    /// Beside another block's whole spot, that block's stack included.
    Beside {
        /// That block, in front of its stack or not.
        block: BlockKey,
        /// Which side of it.
        side: Side,
        /// The new divider: the left or upper side's part, whichever side
        /// the new block is on ([`Share::rest`] turns one into the other).
        share: Option<Share>,
    },
    /// Behind another block, sharing its spot.
    Stack {
        /// That block.
        with: BlockKey,
    },
    /// Along a whole side of a tab, beside everything in it.
    Edge {
        /// The tab.
        tab: TabKey,
        /// Which side of it.
        side: Side,
        /// The new divider, as in [`Self::Beside`].
        share: Option<Share>,
    },
    /// Exactly where a block that could not be matched is
    /// ([`super::Home::Unmatched`]), whose record goes: the same spot, or the
    /// same reason for having none. Refused for any other block: nothing else
    /// gives up its place to a new one.
    InsteadOf {
        /// That block.
        block: BlockKey,
    },
    /// In no tab.
    Detached {
        /// The session.
        session: SessionKey,
        /// Why.
        why: Why,
    },
}

/// A block to make, as its opener describes it. What only the server can
/// say about it, such as who really opened it, has no field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewBlock {
    /// Exactly this key, because another host already chose it: a host link
    /// passes on a new block, or one that exists there is shown here. Absent
    /// everywhere else.
    pub key: Option<BlockKey>,
    /// The creator and preset.
    pub made_by: FlavorRef,
    /// Its name.
    pub name: Option<String>,
    /// SHA-256 of the options. The options travel beside the command, so
    /// receipts never hold secrets and core never has to redact them.
    #[serde(with = "super::digest")]
    #[schemars(with = "String", extend("pattern" = "^[a-z2-7]{52}$"))]
    pub options_digest: [u8; 32],
    /// What happens to the record when its run ends.
    pub on_end: OnEnd,
    /// The block it lives and dies with.
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in.
    pub runs_in: Option<BlockRef>,
    /// Whose work it does. Absent: whoever the caller acts for, else the
    /// caller, or unknown where that would have the block work for itself.
    pub acts_for: Option<Role>,
    /// The block it counts as started by, if that is not the caller. Kept as
    /// [`super::Block::started_by`], as something that was only said.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<Parent>,
    /// Who may see that it exists.
    pub reach: Reach,
    /// The creator's own id for it. A creator's announcement needs one: it is
    /// what makes announcing the same thing twice harmless.
    pub external: Option<ExternalId>,
    /// Only show it here; nothing is started ([`super::Block::borrowed`]).
    /// Needs a key and another host.
    pub borrow: bool,
    /// Whether it starts now.
    pub start: StartNow,
    /// What a person hears of it from its first moment. Absent: what its
    /// session says. Given, it takes the right to organize the session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notices: Option<Notices>,
}

/// What a new block counts as started by, where its opener says so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Parent {
    /// No block, though one may be asking.
    Nobody,
    /// This block, of the same host.
    Block(BlockKey),
}

/// Whether a new block starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum StartNow {
    /// Start it.
    Yes,
    /// Saved but not started, as a restore does.
    Later,
    /// It is already running; its creator is announcing it.
    AlreadyRunning,
}

/// A tab to make, with everything in it.
///
/// A block can be bound only to one that already has a key, so a bound pair
/// takes two requests: the parent, then the block bound to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewTab {
    /// Its name.
    pub name: Option<String>,
    /// Whether it starts locked.
    pub locked: bool,
    /// Its blocks.
    pub layout: LayoutNode<NewStack>,
}

/// A stack to make. Refused when it is empty or its front is past its last
/// block, as a [`super::Stack`] is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NewStack {
    /// Its blocks, in strip order.
    pub blocks: Vec<NewBlock>,
    /// The index of the one in front.
    pub front: u16,
}

/// How a block gets a name that no other block has ([`Op::BlockRename`]):
/// with `-2` or the next free number behind it. It keeps the one it has if
/// that is one of these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Apart {
    /// The name that the sender gave it before. A block with any other one
    /// keeps it: somebody chose that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub had: Option<String>,
}

/// One request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Op {
    /// Make a session; refused if the name is taken.
    SessionCreate {
        /// Its name.
        name: String,
        /// Whether it survives empty.
        lifetime: SessionLifetime,
        /// Its attributes.
        attrs: Attrs,
        /// Its first tabs.
        tabs: Vec<NewTab>,
    },
    /// Make a session unless one with this name exists.
    SessionEnsure {
        /// Its name.
        name: String,
        /// Whether it survives empty.
        lifetime: SessionLifetime,
        /// Its attributes.
        attrs: Attrs,
        /// Its first tabs.
        tabs: Vec<NewTab>,
    },
    /// Rename a session.
    SessionRename {
        /// The session.
        session: SessionKey,
        /// Its new name.
        name: String,
    },
    /// Change whether a session survives empty.
    SessionSetLifetime {
        /// The session.
        session: SessionKey,
        /// The new lifetime.
        lifetime: SessionLifetime,
    },
    /// Link a session into a project, or unlink it.
    SessionSetProject {
        /// The session.
        session: SessionKey,
        /// The project.
        project: Option<String>,
    },
    /// Change what a person hears of the blocks made in a session from now on.
    /// Those that are there keep what they have.
    SessionNotices {
        /// The session.
        session: SessionKey,
        /// What is heard of a new one.
        notices: Notices,
    },
    /// Put a session in front of another of this host, or last.
    ///
    /// The order is everyone's, so it takes the right to organize the host.
    SessionMove {
        /// The session.
        session: SessionKey,
        /// The one it goes in front of; last if left out.
        before: Option<SessionKey>,
    },
    /// Accept an imported session ([`super::Session::awaiting`]).
    SessionAccept {
        /// The session.
        session: SessionKey,
        /// The revision the caller saw.
        expected: Revision,
    },
    /// Open several blocks and their layout, all or nothing.
    TabOpen {
        /// The session.
        session: SessionKey,
        /// Where in its order; the end if left out.
        index: Option<u16>,
        /// The tab.
        tab: NewTab,
    },
    /// Name a tab, or clear its name.
    TabRename {
        /// The tab.
        tab: TabKey,
        /// Its new name.
        name: Option<String>,
    },
    /// Lock or unlock a tab.
    TabLock {
        /// The tab.
        tab: TabKey,
        /// Whether it is locked.
        locked: bool,
    },
    /// Move a tab, and every block in it, to a place in a session's order.
    ///
    /// Blocks bound to one in the tab, or that one in it is bound to, come
    /// along when they are detached. Refused, naming the block, when one is
    /// placed in another tab: a bound pair is never split between sessions.
    TabMove {
        /// The tab.
        tab: TabKey,
        /// The session.
        to: SessionKey,
        /// Where in its order.
        index: u16,
    },
    /// Make a block, or find the one its creator's own id already names here.
    ///
    /// Announcing one that is here ([`StartNow::AlreadyRunning`]) updates its
    /// name, whom it acts for, its reach and its run, and never its place.
    /// One that left may come back under the same key. If a person closed it,
    /// an announcement is refused and any other request to open it brings it
    /// back.
    Open {
        /// The block.
        block: Box<NewBlock>,
        /// Where it goes.
        at: PlaceAt,
        /// The host it runs on; this one if left out.
        on: Option<HostKey>,
    },
    /// Put a block somewhere else. If it is closing, that close is undone.
    ///
    /// To another session it takes what is bound to it and what is drawn in
    /// its spot. Refused, naming the block, when that would part it from one
    /// with a spot of its own, or from the block it is bound to.
    Place {
        /// The block.
        block: BlockKey,
        /// Where it goes.
        at: PlaceAt,
    },
    /// Exchange two blocks' spots.
    Swap {
        /// One block.
        a: BlockKey,
        /// The other.
        b: BlockKey,
    },
    /// Move the divider that separates two blocks.
    SetDivider {
        /// Two blocks on opposite sides of it, in either order.
        between: (BlockKey, BlockKey),
        /// The left or upper side's part.
        share: Share,
    },
    /// Make a block its stack's default front.
    SetFront {
        /// The block.
        block: BlockKey,
    },
    /// Name a block, or clear its name.
    BlockRename {
        /// The block.
        block: BlockKey,
        /// Its new name.
        name: Option<String>,
        /// Name it apart from all others.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        apart: Option<Apart>,
    },
    /// Add tags to a block, and take tags off it. An unchanged set is no
    /// change. At most [`super::MAX_TAGS`] after it.
    BlockTag {
        /// The block.
        block: BlockKey,
        /// Tags to add. One already there stays.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        add: BTreeSet<TagName>,
        /// Tags to take off. One that is not there is no change.
        #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
        remove: BTreeSet<TagName>,
    },
    /// Change what a person hears of a block. Whoever may arrange nothing
    /// but this block may not.
    BlockNotices {
        /// The block.
        block: BlockKey,
        /// What is heard now.
        notices: Notices,
    },
    /// Change who may see that a block exists.
    SetReach {
        /// The block.
        block: BlockKey,
        /// The new reach.
        reach: Reach,
    },
    /// Change whose work a block does. Only from the creator that announced
    /// it, which may move its own block between [`Role::One`] and
    /// [`Role::Shared`].
    SetActsFor {
        /// The block.
        block: BlockKey,
        /// Whose work it does now.
        acts_for: Role,
    },
    /// Tie a block to others anew, as when a conversation resumes in another
    /// terminal. Both links are replaced; one left out is removed. Only from
    /// the server or the owning creator.
    ///
    /// It takes its new parent's session, with what is bound to it, and is
    /// refused if it would have to leave a tab for that. Shown with a block it
    /// was tied to, it is shown with the new one instead.
    Rebind {
        /// The block.
        block: BlockKey,
        /// The block it now lives and dies with.
        bound_to: Option<BlockKey>,
        /// The block it can now be seen running in.
        runs_in: Option<BlockRef>,
    },
    /// Close something, undoable for a while.
    Close {
        /// What.
        target: CloseTarget,
        /// How long it can be undone. Zero closes at once.
        undo_for_ms: u32,
        /// Refuse unless nothing is running in it.
        only_if_empty: bool,
        /// Kill at once when it lands, instead of asking first and killing
        /// after a grace period.
        force: bool,
    },
    /// Undo a close that has not landed.
    UndoClose {
        /// The close; the newest the caller may reach if left out.
        close: Option<OperationId>,
    },
    /// Stop a run and keep its block.
    StopRun {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// Kill it at once, instead of asking first and killing after a grace
        /// period.
        force: bool,
    },
    /// Start a block again.
    RunAgain {
        /// The block.
        block: BlockKey,
        /// The revision the caller saw.
        expected: Revision,
        /// SHA-256 of new options, or of those that `host.review` said would
        /// run, which then need not come with it. Absent runs what its creator
        /// says now.
        #[serde(default, with = "super::digest")]
        #[schemars(with = "Option<String>", extend("pattern" = "^[a-z2-7]{52}$"))]
        options_digest: Option<[u8; 32]>,
    },
    /// Undo an earlier request that only organized things, exactly: a tab
    /// comes back as it was. Refused once anything it touched has changed.
    /// Undoing the undo does it again.
    Undo {
        /// That request.
        original: OperationId,
    },
}
