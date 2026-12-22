//! The requests that change a [`super::Model`]. Each names only what it
//! changes. The rules that apply them live elsewhere; this is vocabulary.

use serde::{Deserialize, Serialize};

use super::facts::Facts;
use super::ids::{BlockRef, HostKey};
use super::layout::{LayoutNode, Share, Side, Stack};
use super::names::{ExternalId, FlavorRef};
use super::open::Open;
use super::party::{Attribution, Reach, Role};
use super::record::{OnEnd, Why};
use super::run::{CloseTarget, Outcome};
use crate::activation::{ProcIdentity, SessionLifetime};
use crate::keys::{BlockKey, CreatorGeneration, OperationId, Revision, RunId, SessionKey, TabKey};
use crate::session::Attrs;

/// Where to put a block. A share left out is [`Share::HALF`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
/// say about it is [`Filled`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBlock {
    /// Exactly this key, because another host already chose it: a host link
    /// passes on a new block, or one that exists there is shown here. Absent
    /// everywhere else.
    pub key: Option<BlockKey>,
    /// The creator and preset.
    pub made_by: FlavorRef,
    /// Its name.
    pub name: Option<String>,
    /// SHA-256 of the options' bytes, exactly as the creator gave them. Never
    /// of JSON written again: the order of its members is up to the build,
    /// and a retry with another digest is another request. The options travel beside the command, so
    /// receipts never hold secrets and core never has to redact them.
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
}

/// What only the server can say about a new block. It goes to `apply` beside
/// the request, one for each [`NewBlock`] in it, in the order the request
/// lists them.
///
/// No caller sends it, so it has no serialized form, and a retry that finds
/// different ones is still the same request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Filled {
    /// What the registered creator declared for the flavor, or
    /// [`Facts::UNSEEN`].
    pub facts: Facts,
    /// The caller; for a block its creator announces, whoever the creator
    /// says, with [`super::Evidence::Vouched`].
    pub started_by: Attribution,
}

/// Whether a new block starts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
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
/// takes two requests: the parent, then the block bound to it. A store that
/// writes whole records, such as a migration, goes through
/// [`super::Model::load`] instead.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewStack {
    /// Its blocks, in strip order.
    pub blocks: Vec<NewBlock>,
    /// The index of the one in front.
    pub front: u16,
}

/// Why a creator takes something back ([`Op::Withdraw`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Withdrawn {
    /// It ended. Its last run is kept with how, among the past ones.
    Ended {
        /// How.
        outcome: Open<Outcome>,
    },
    /// It was put away. It may come back, and what remembers its name still
    /// does.
    Archived,
    /// It goes on, and is no longer shared with phux. Its name goes from
    /// everything that remembers it, answers kept for retries included.
    NotShared,
}

/// A block a 1.x layout shows from another host ([`Op::SessionArrange`]). All
/// it knows of it is where it was, so it becomes [`super::Home::Unmatched`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntry {
    /// Its key here. The adapter works it out from what the layout says, the
    /// same every time.
    pub key: BlockKey,
    /// What it is taken to be, until it is matched.
    pub made_by: FlavorRef,
    /// The host's 1.x name.
    pub host_name: String,
    /// Its number there, which may mean another block by now.
    pub old_id: u32,
}

/// A tab in a whole layout ([`Op::SessionArrange`]).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArrangedTab {
    /// Its key, chosen by the client that made it.
    pub key: TabKey,
    /// Its name.
    pub name: Option<String>,
    /// Its blocks, all of this session.
    pub layout: LayoutNode<Stack>,
}

/// One request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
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
    /// Accept an imported session ([`super::Session::awaiting`]).
    SessionAccept {
        /// The session.
        session: SessionKey,
        /// The revision the caller saw.
        expected: Revision,
    },
    /// Have an imported session wait to be accepted again. Only for a client
    /// older than 2.0 ([`super::Given::line1`]), whose undo of an accept says
    /// no more than this. Every other undo is [`Self::Undo`].
    SessionAwait {
        /// The session.
        session: SessionKey,
    },
    /// Replace every tab of a session. Only for a client older than 2.0
    /// ([`super::Given::line1`]), which sends no smaller request and chooses
    /// the tab keys itself.
    ///
    /// A block left out stays in the session, in no tab. A tab that keeps its
    /// key keeps its lock, and one left out must not be locked. The unmatched
    /// blocks of the session are exactly the entries listed: missing ones are
    /// made, and others go. Nothing is sent to their hosts.
    SessionArrange {
        /// The session.
        session: SessionKey,
        /// Its tabs in order, with their revisions, as the caller saw them.
        seen: Vec<(TabKey, Revision)>,
        /// Its new tabs, in order.
        tabs: Vec<ArrangedTab>,
        /// Every entry in them that is from another host.
        remote: Vec<RemoteEntry>,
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
    /// A close's time is up. Only from the server.
    CloseExpired {
        /// The close.
        close: OperationId,
    },
    /// Another host confirmed a close it was owed, or was itself removed.
    /// Only from the server.
    OwedSettled {
        /// The host.
        host: HostKey,
        /// The block closed there.
        block: BlockKey,
        /// The close it confirmed ([`super::Owed::close`]). An answer to an
        /// earlier one settles nothing.
        close: OperationId,
    },
    /// Replace what a block's creator declared, after it was installed or
    /// updated. Only from the server.
    ///
    /// Refused when they contradict how the block is now: in a tab but not
    /// placeable, bound to by others but taking none, or unbound but needing
    /// to be. The old facts then stand until it fits.
    SetFacts {
        /// The block.
        block: BlockKey,
        /// What the creator declares now.
        facts: Facts,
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
        /// SHA-256 of new options; absent keeps the stored ones.
        options_digest: Option<[u8; 32]>,
    },
    /// Undo an earlier request that only organized things, exactly: a tab
    /// comes back as it was. Refused once anything it touched has changed.
    /// Undoing the undo does it again.
    Undo {
        /// That request.
        original: OperationId,
    },
    /// Ask once more for a start nobody confirmed. Only from the server.
    ///
    /// The registration that was asked is gone, and its request may never have
    /// arrived. The run goes to `generation`, which must be live and newer,
    /// keeps its number, and is still starting: whoever is asked now can say
    /// that it started or failed. The creator must be one that never starts
    /// the same run twice. Refused for what runs in the server's hands
    /// ([`super::EndsWith::Server`]): it may have started unseen.
    StartAgain {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// The registration that is asked now.
        generation: CreatorGeneration,
    },
    /// Give a run to a registration that proved it is its own. Only from the
    /// server, which checked the proof: a creator can't claim this.
    ///
    /// Also from another live registration that took it meanwhile.
    /// `generation` must be live and newer. The run stays as it is. One that
    /// is still starting is asked for again instead ([`Self::StartAgain`]).
    HandOver {
        /// The block, which may be gone if the run still has to stop.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// The registration that has it from now on.
        generation: CreatorGeneration,
    },
    /// A run started. Only from the server or the owning creator.
    ///
    /// The creator may also start the next run by itself, on a block that was
    /// kept after the last one ended. Sent again for a run that is going, it
    /// may add the process.
    RunStarted {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// The creator's registration that started it.
        generation: CreatorGeneration,
        /// Its process, when there is one.
        proc: Option<ProcIdentity>,
    },
    /// A creator that registered again still has a run, whatever phux last
    /// heard of it. A stopping one is still stopping, and one whose block is
    /// gone is told again to stop. Only from
    /// the server or the owning creator.
    RunResumed {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// The creator's new registration, which owns the run from now on.
        generation: CreatorGeneration,
        /// Its process, when there is one.
        proc: Option<ProcIdentity>,
    },
    /// A run ended, or never started ([`Outcome::ends_in`] says which). Only
    /// from the server or the owning creator. For a run whose block is gone
    /// this settles its [`super::PendingStop`].
    RunEnded {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// How it ended.
        outcome: Outcome,
    },
    /// A run's handle is gone. Only from the server or the owning creator.
    RunLost {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
    },
    /// What a run needs to go on another time. The bytes go beside the
    /// request to the store. Only from the server or the owning creator.
    ///
    /// They are dropped in the commit that says a process exited: whoever
    /// ended it was done with it. After a signal or an end nobody saw they
    /// stay, to recover from.
    RunSaved {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// SHA-256 of the bytes; absent when there is nothing any more.
        digest: Option<[u8; 32]>,
    },
    /// A creator takes back what it announced ([`Withdrawn`]). The block goes,
    /// running or not, and is not marked as closed, so it may come back. Only
    /// from the server or the owning creator, also for a block that is already
    /// gone.
    Withdraw {
        /// The block.
        block: BlockKey,
        /// Why.
        why: Withdrawn,
    },
}
