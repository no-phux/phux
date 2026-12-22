//! The requests that change a [`super::Model`]. Each names only what it
//! changes. The rules that apply them live elsewhere; this is vocabulary.

use serde::{Deserialize, Serialize};

use super::facts::Facts;
use super::ids::BlockRef;
use super::layout::{LayoutNode, Share, Side};
use super::names::{ExternalId, FlavorRef};
use super::party::{ActsFor, Attribution, Reach};
use super::record::{Home, OnEnd, Why};
use super::run::{CloseTarget, Outcome, RunState};
use crate::activation::{ProcIdentity, SessionLifetime};
use crate::keys::{BlockKey, OperationId, Revision, RunId, SessionKey, TabKey};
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
    /// In no tab.
    Detached {
        /// The session.
        session: SessionKey,
        /// Why.
        why: Why,
    },
}

/// A block to make.
///
/// The server fills `facts` and `started_by`, so a retry of one request may
/// carry different ones; they are not part of what makes two requests equal.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewBlock {
    /// Only from a host link: use exactly this key, so both hosts agree.
    pub key: Option<BlockKey>,
    /// The creator and preset.
    pub made_by: FlavorRef,
    /// What the registered creator declared for that flavor, or
    /// [`Facts::UNSEEN`]. Filled by the server; never taken from a client.
    pub facts: Facts,
    /// Its name.
    pub name: Option<String>,
    /// SHA-256 of the options. The options travel beside the command, so
    /// receipts never hold secrets and core never has to redact them.
    pub options_digest: [u8; 32],
    /// What happens to the record when its run ends.
    pub on_end: OnEnd,
    /// The block it lives and dies with.
    pub bound_to: Option<BlockKey>,
    /// The block it can be seen running in.
    pub runs_in: Option<BlockRef>,
    /// Who started it on the creator's side. Only for a block its creator
    /// announces, with [`super::Evidence::Vouched`]; everywhere else it is
    /// absent and the caller is recorded.
    pub started_by: Option<Attribution>,
    /// Whose work it does. Absent: whoever the caller acts for, else the
    /// caller.
    pub acts_for: Option<ActsFor>,
    /// Who may see that it exists.
    pub reach: Reach,
    /// The creator's own id for it.
    pub external: Option<ExternalId>,
    /// Whether it starts now.
    pub start: StartNow,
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
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewTab {
    /// Its name.
    pub name: Option<String>,
    /// Its blocks. Each leaf is one stack, the first block in front; an
    /// empty one is refused.
    pub layout: LayoutNode<Vec<NewBlock>>,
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
    /// Accept an imported session ([`super::Session::intake`]).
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
    TabMove {
        /// The tab.
        tab: TabKey,
        /// The session.
        to: SessionKey,
        /// Where in its order.
        index: u16,
    },
    /// Make a block.
    Open {
        /// The block.
        block: Box<NewBlock>,
        /// Where it goes.
        at: PlaceAt,
        /// Where it runs.
        on: Home,
    },
    /// Put a block somewhere else.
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
    /// Close something, undoable for a while.
    Close {
        /// What.
        target: CloseTarget,
        /// How long it can be undone. Zero closes at once.
        undo_for_ms: u32,
        /// Refuse unless nothing is running in it.
        only_if_empty: bool,
        /// Stop what does not stop when asked.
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
    /// Stop a run and keep its block.
    StopRun {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// Stop it even if it does not stop when asked.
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
    /// Undo an earlier request.
    Undo {
        /// That request.
        original: OperationId,
    },
    /// A run started. Only from the server or the owning creator.
    RunStarted {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// Its process, when there is one.
        proc: Option<ProcIdentity>,
    },
    /// A run ended. Only from the server or the owning creator.
    RunEnded {
        /// The block.
        block: BlockKey,
        /// The run.
        run: RunId,
        /// The state it ended in.
        state: RunState,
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
}
