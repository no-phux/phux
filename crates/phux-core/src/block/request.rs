//! The requests that change a [`super::Model`]. Each names only what it
//! changes. The rules that apply them live elsewhere; this is vocabulary.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::facts::Facts;
use super::ids::{BlockRef, HostKey};
use super::layout::Share;
use super::names::TagName;
use super::open::Open;
use super::party::{Reach, Role};
use super::run::{CloseTarget, Outcome};
use crate::activation::{ProcIdentity, SessionLifetime};
use crate::keys::{BlockKey, CreatorGeneration, OperationId, Revision, RunId, SessionKey, TabKey};
use crate::session::Attrs;

mod arranged;
mod new;

pub use arranged::{ArrangedTab, RemoteEntry};
pub use new::{Filled, NewBlock, NewStack, NewTab, PlaceAt, StartNow};

/// How a block gets a name that no other block has ([`Op::BlockRename`]):
/// with `-2` or the next free number behind it. It keeps the one it has if
/// that is one of these.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Apart {
    /// The name that the sender gave it before. A block with any other one
    /// keeps it: somebody chose that.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub had: Option<String>,
}

impl Apart {
    /// Whether `name` is one that it makes of `base`: that, or that with a
    /// number behind it.
    #[must_use]
    pub fn makes(base: &str, name: &str) -> bool {
        let is_base = |head: &str| head.eq_ignore_ascii_case(base);
        let is_number = |n: &str| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit());
        let numbered = name.rsplit_once('-');
        is_base(name) || numbered.is_some_and(|(head, n)| is_base(head) && is_number(n))
    }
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
        /// Name it apart from all others.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        apart: Option<Apart>,
    },
    /// Add tags to a block, and take tags off it. Needs Organize. An
    /// unchanged set is no change. At most [`super::MAX_TAGS`] after it.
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
    /// Stop a run and keep its block. Said again with `force`, it is killed
    /// after all. It is remembered until the run ends: a creator that was away
    /// is asked when it has the run again.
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
        /// SHA-256 of new options; absent keeps the stored ones. They take the
        /// right to open such a block there, whatever was given on this one.
        #[serde(default, with = "super::digest")]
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
    /// Forget creators' ids nobody can miss, the oldest first. Only from the
    /// server, now and then; sent again until nothing goes any more.
    ///
    /// One goes when its block left [`super::FORGET_IDS_AFTER_MS`] ago: ended,
    /// archived, or gone with another. Never one that a person closed, that is
    /// no longer shared, that a run still has to stop for, or whose block a
    /// kept answer names. Announced after that, it is a new block.
    ForgetIds {
        /// How many go at most, to keep one commit small.
        at_most: u32,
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
        /// Why it never started, for a person ([`super::Run::why`]).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        why: Option<String>,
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
        #[serde(default, with = "super::digest")]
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
