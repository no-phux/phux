//! The changes a client can ask for.

use std::collections::BTreeSet;

use phux_core::block::{
    Apart, Block, BlockKey, CloseTarget, FlavorRef, HostKey, LayoutNode, NewBlock, NewStack,
    NewTab, Notices, OnEnd, Op, Opaque, PlaceAt, Reach, RunId, Share, StartNow, TabKey, TagName,
    Why,
};
use phux_core::{Attrs, OperationId, Revision, SessionKey, SessionLifetime};
use sha2::{Digest as _, Sha256};

/// One small change, naming only what it changes.
///
/// There is no request here that carries a layout of blocks that exist, so a
/// client that read the session long ago can't undo what others did since.
///
/// The options of new blocks travel beside it ([`Self::options`]) and are
/// never printed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    op: Op,
    options: Vec<Opaque>,
}

/// A block to make, and what its creator is to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Opening {
    /// The block. Its digest is worked out from the options when it is sent.
    pub block: NewBlock,
    /// The creator's own options, such as the command to run.
    pub options: Opaque,
}

/// A tab to make, with everything in it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenTab {
    /// Its name, if a person gave it one.
    pub name: Option<String>,
    /// Whether it starts locked.
    pub locked: bool,
    /// Its blocks.
    pub layout: LayoutNode<OpenStack>,
}

/// A spot to make in an [`OpenTab`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OpenStack {
    /// Its blocks, in strip order.
    pub blocks: Vec<Opening>,
    /// The index of the one in front.
    pub front: u16,
}

impl Opening {
    /// A block that starts now, goes when its run ends, and is seen by
    /// whoever may see its session. Change [`Self::block`] for anything else.
    #[must_use]
    pub const fn new(made_by: FlavorRef, options: Opaque) -> Self {
        let block = NewBlock {
            key: None,
            made_by,
            name: None,
            options_digest: [0; 32],
            on_end: OnEnd::Remove,
            bound_to: None,
            runs_in: None,
            acts_for: None,
            parent: None,
            reach: Reach::Granted,
            external: None,
            borrow: false,
            start: StartNow::Yes,
            notices: None,
        };
        Self { block, options }
    }

    /// The block as a request holds it, with its options put aside in order.
    fn put(&self, options: &mut Vec<Opaque>) -> NewBlock {
        options.push(self.options.clone());
        NewBlock {
            options_digest: digest(&self.options),
            ..self.block.clone()
        }
    }
}

impl OpenTab {
    /// A tab with one block and no name.
    #[must_use]
    pub fn of(block: Opening) -> Self {
        Self {
            name: None,
            locked: false,
            layout: LayoutNode::Leaf(OpenStack {
                blocks: vec![block],
                front: 0,
            }),
        }
    }

    fn put(&self, options: &mut Vec<Opaque>) -> NewTab {
        NewTab {
            name: self.name.clone(),
            locked: self.locked,
            layout: put_all(&self.layout, options),
        }
    }
}

fn put_all(node: &LayoutNode<OpenStack>, options: &mut Vec<Opaque>) -> LayoutNode<NewStack> {
    match node {
        LayoutNode::Leaf(stack) => LayoutNode::Leaf(NewStack {
            blocks: stack.blocks.iter().map(|b| b.put(options)).collect(),
            front: stack.front,
        }),
        LayoutNode::Split(split) => {
            let first = put_all(&split.first, options);
            let second = put_all(&split.second, options);
            LayoutNode::split(split.axis, split.share, first, second)
        }
    }
}

fn digest(options: &Opaque) -> [u8; 32] {
    Sha256::digest(&options.bytes).into()
}

impl Request {
    const fn plain(op: Op) -> Self {
        let options = Vec::new();
        Self { op, options }
    }

    /// What to send.
    #[must_use]
    pub const fn op(&self) -> &Op {
        &self.op
    }

    /// What to send beside it: the options of each block it makes, in order,
    /// or those of the run it starts.
    #[must_use]
    pub fn options(&self) -> &[Opaque] {
        &self.options
    }

    /// The request, and the options of its new blocks.
    #[must_use]
    pub fn into_parts(self) -> (Op, Vec<Opaque>) {
        (self.op, self.options)
    }

    /// Make a block, placed from the start. `on` is the host it runs on, this
    /// session's own if left out.
    #[must_use]
    pub fn open(block: &Opening, at: PlaceAt, on: Option<HostKey>) -> Self {
        let mut options = Vec::new();
        let block = Box::new(block.put(&mut options));
        let op = Op::Open { block, at, on };
        Self { op, options }
    }

    /// Show a block of `host` here as well. It goes on there, and closing it
    /// here only takes it off this host's screens.
    #[must_use]
    pub fn show(there: &Block, host: HostKey, at: PlaceAt) -> Self {
        let mut new = Opening::new(
            (*there.made_by).clone(),
            // Nothing is started with them.
            Opaque {
                format: "none".into(),
                bytes: Vec::new().into(),
            },
        );
        new.block.key = Some(there.key);
        new.block.name.clone_from(&there.name);
        new.block.borrow = true;
        new.block.start = StartNow::Later;
        Self::open(&new, at, Some(host))
    }

    /// Make a tab and everything in it, all or nothing. `index` is its place
    /// in the order, the end if left out.
    #[must_use]
    pub fn open_tab(session: SessionKey, index: Option<u16>, tab: &OpenTab) -> Self {
        let mut options = Vec::new();
        let tab = tab.put(&mut options);
        let op = Op::TabOpen {
            session,
            index,
            tab,
        };
        Self { op, options }
    }

    /// Make a session with these tabs. Refused when another has its name.
    #[must_use]
    pub fn create_session(
        name: String,
        lifetime: SessionLifetime,
        attrs: Attrs,
        tabs: &[OpenTab],
    ) -> Self {
        let mut options = Vec::new();
        let tabs = tabs.iter().map(|tab| tab.put(&mut options)).collect();
        let op = Op::SessionCreate {
            name,
            lifetime,
            attrs,
            tabs,
        };
        Self { op, options }
    }

    /// The same, but find the session with this name when there is one. It is
    /// then not changed.
    #[must_use]
    pub fn ensure_session(
        name: String,
        lifetime: SessionLifetime,
        attrs: Attrs,
        tabs: &[OpenTab],
    ) -> Self {
        let mut options = Vec::new();
        let tabs = tabs.iter().map(|tab| tab.put(&mut options)).collect();
        let op = Op::SessionEnsure {
            name,
            lifetime,
            attrs,
            tabs,
        };
        Self { op, options }
    }

    /// Link a session into a project, or unlink it.
    #[must_use]
    pub const fn set_project(session: SessionKey, project: Option<String>) -> Self {
        Self::plain(Op::SessionSetProject { session, project })
    }

    /// Start a block that ended again, as it was or with new options. `seen`
    /// is its revision as the person saw it.
    #[must_use]
    pub fn run_again(block: BlockKey, seen: Revision, options: Option<Opaque>) -> Self {
        let op = Op::RunAgain {
            block,
            expected: seen,
            options_digest: options.as_ref().map(digest),
        };
        let options = options.into_iter().collect();
        Self { op, options }
    }

    /// Start a block again with what `host.review` said it would run, which has
    /// this digest, and with nothing else.
    #[must_use]
    pub const fn run_reviewed(block: BlockKey, seen: Revision, digest: [u8; 32]) -> Self {
        Self::plain(Op::RunAgain {
            block,
            expected: seen,
            options_digest: Some(digest),
        })
    }

    /// Stop a run and keep its block. `force` kills it without asking first.
    #[must_use]
    pub const fn stop(block: BlockKey, run: RunId, force: bool) -> Self {
        Self::plain(Op::StopRun { block, run, force })
    }

    /// Put a block somewhere else.
    #[must_use]
    pub const fn place(block: BlockKey, at: PlaceAt) -> Self {
        Self::plain(Op::Place { block, at })
    }

    /// Take a block off every screen. It keeps running.
    #[must_use]
    pub const fn hide(block: BlockKey, session: SessionKey) -> Self {
        let why = Why::Hidden;
        Self::place(block, PlaceAt::Detached { session, why })
    }

    /// Exchange two blocks' spots.
    #[must_use]
    pub const fn swap(a: BlockKey, b: BlockKey) -> Self {
        Self::plain(Op::Swap { a, b })
    }

    /// Move the divider between two blocks, for everyone. `share` is the left
    /// or upper side's part. Sent once, when a drag ends.
    #[must_use]
    pub const fn divider(a: BlockKey, b: BlockKey, share: Share) -> Self {
        let between = (a, b);
        Self::plain(Op::SetDivider { between, share })
    }

    /// Put a block in front of its stack for clients that have not chosen one
    /// themselves. Choosing here only is [`super::Own::focus`].
    #[must_use]
    pub const fn bring_forward(block: BlockKey) -> Self {
        Self::plain(Op::SetFront { block })
    }

    /// Name a block, or clear its name.
    #[must_use]
    pub const fn rename_block(block: BlockKey, name: Option<String>) -> Self {
        Self::plain(Op::BlockRename {
            block,
            name,
            apart: None,
        })
    }

    /// Name a block so that no other one has the name: with a number behind it
    /// if need be. One that has a name keeps it, unless that is the one it `had`
    /// from here. What it is called then, its records say.
    #[must_use]
    pub const fn name_apart(block: BlockKey, name: String, had: Option<String>) -> Self {
        Self::plain(Op::BlockRename {
            block,
            name: Some(name),
            apart: Some(Apart { had }),
        })
    }

    /// Add tags to a block, and take tags off it.
    #[must_use]
    pub const fn tag(block: BlockKey, add: BTreeSet<TagName>, remove: BTreeSet<TagName>) -> Self {
        Self::plain(Op::BlockTag { block, add, remove })
    }

    /// Change what a person hears of a block.
    #[must_use]
    pub const fn notices(block: BlockKey, notices: Notices) -> Self {
        Self::plain(Op::BlockNotices { block, notices })
    }

    /// Change what a person hears of the blocks made in a session from now on.
    #[must_use]
    pub const fn session_notices(session: SessionKey, notices: Notices) -> Self {
        Self::plain(Op::SessionNotices { session, notices })
    }

    /// Name a tab, or clear its name. Never send a title that was made up for
    /// a tab without one.
    #[must_use]
    pub const fn rename_tab(tab: TabKey, name: Option<String>) -> Self {
        Self::plain(Op::TabRename { tab, name })
    }

    /// Lock or unlock a tab.
    #[must_use]
    pub const fn lock_tab(tab: TabKey, locked: bool) -> Self {
        Self::plain(Op::TabLock { tab, locked })
    }

    /// Move a tab, and everything in it, to a place in a session's order.
    #[must_use]
    pub const fn move_tab(tab: TabKey, to: SessionKey, index: u16) -> Self {
        Self::plain(Op::TabMove { tab, to, index })
    }

    /// Rename a session.
    #[must_use]
    pub const fn rename_session(session: SessionKey, name: String) -> Self {
        Self::plain(Op::SessionRename { session, name })
    }

    /// Put a session in front of another of its host, or last.
    #[must_use]
    pub const fn move_session(session: SessionKey, before: Option<SessionKey>) -> Self {
        Self::plain(Op::SessionMove { session, before })
    }

    /// Change whether a session survives empty.
    #[must_use]
    pub const fn set_lifetime(session: SessionKey, lifetime: SessionLifetime) -> Self {
        Self::plain(Op::SessionSetLifetime { session, lifetime })
    }

    /// Close a block, a tab with everything in it, or a session. The server
    /// says what that takes along, and it can be undone for `undo_for_ms`.
    #[must_use]
    pub const fn close(target: CloseTarget, undo_for_ms: u32) -> Self {
        Self::plain(Op::Close {
            target,
            undo_for_ms,
            only_if_empty: false,
            force: false,
        })
    }

    /// Close it only if nothing in it runs.
    #[must_use]
    pub const fn close_if_empty(target: CloseTarget) -> Self {
        Self::plain(Op::Close {
            target,
            undo_for_ms: 0,
            only_if_empty: true,
            force: false,
        })
    }

    /// Close it now and kill what does not stop.
    #[must_use]
    pub const fn kill(target: CloseTarget) -> Self {
        Self::plain(Op::Close {
            target,
            undo_for_ms: 0,
            only_if_empty: false,
            force: true,
        })
    }

    /// Undo a close; the newest one if left out.
    #[must_use]
    pub const fn undo_close(close: Option<OperationId>) -> Self {
        Self::plain(Op::UndoClose { close })
    }

    /// Undo an earlier change.
    #[must_use]
    pub const fn undo(original: OperationId) -> Self {
        Self::plain(Op::Undo { original })
    }
}
