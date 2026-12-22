//! The changes a client can ask for.

use phux_core::block::{
    BlockKey, CloseTarget, HostKey, NewBlock, NewTab, Op, PlaceAt, Share, TabKey, Why,
};
use phux_core::{OperationId, SessionKey, SessionLifetime};

/// One small change, naming only what it changes.
///
/// There is no request here that carries a layout of blocks that exist, so a
/// client that read the session long ago can't undo what others did since.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request(Op);

impl From<Request> for Op {
    fn from(request: Request) -> Self {
        request.0
    }
}

impl Request {
    /// What to send.
    #[must_use]
    pub const fn op(&self) -> &Op {
        &self.0
    }

    /// Make a block, placed from the start. `on` is the host it runs on, this
    /// session's own if left out.
    #[must_use]
    pub fn open(block: NewBlock, at: PlaceAt, on: Option<HostKey>) -> Self {
        let block = Box::new(block);
        Self(Op::Open { block, at, on })
    }

    /// Make a tab and everything in it, all or nothing. `index` is its place
    /// in the order, the end if left out.
    #[must_use]
    pub const fn open_tab(session: SessionKey, index: Option<u16>, tab: NewTab) -> Self {
        Self(Op::TabOpen {
            session,
            index,
            tab,
        })
    }

    /// Put a block somewhere else.
    #[must_use]
    pub const fn place(block: BlockKey, at: PlaceAt) -> Self {
        Self(Op::Place { block, at })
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
        Self(Op::Swap { a, b })
    }

    /// Move the divider between two blocks, for everyone. `share` is the left
    /// or upper side's part. Sent once, when a drag ends.
    #[must_use]
    pub const fn divider(a: BlockKey, b: BlockKey, share: Share) -> Self {
        let between = (a, b);
        Self(Op::SetDivider { between, share })
    }

    /// Put a block in front of its stack for clients that have not chosen one
    /// themselves. Choosing here only is [`super::Own::focus`].
    #[must_use]
    pub const fn bring_forward(block: BlockKey) -> Self {
        Self(Op::SetFront { block })
    }

    /// Name a block, or clear its name.
    #[must_use]
    pub const fn rename_block(block: BlockKey, name: Option<String>) -> Self {
        Self(Op::BlockRename { block, name })
    }

    /// Name a tab, or clear its name. Never send a title that was made up for
    /// a tab without one.
    #[must_use]
    pub const fn rename_tab(tab: TabKey, name: Option<String>) -> Self {
        Self(Op::TabRename { tab, name })
    }

    /// Lock or unlock a tab.
    #[must_use]
    pub const fn lock_tab(tab: TabKey, locked: bool) -> Self {
        Self(Op::TabLock { tab, locked })
    }

    /// Move a tab, and everything in it, to a place in a session's order.
    #[must_use]
    pub const fn move_tab(tab: TabKey, to: SessionKey, index: u16) -> Self {
        Self(Op::TabMove { tab, to, index })
    }

    /// Rename a session.
    #[must_use]
    pub const fn rename_session(session: SessionKey, name: String) -> Self {
        Self(Op::SessionRename { session, name })
    }

    /// Change whether a session survives empty.
    #[must_use]
    pub const fn set_lifetime(session: SessionKey, lifetime: SessionLifetime) -> Self {
        Self(Op::SessionSetLifetime { session, lifetime })
    }

    /// Close a block, a tab with everything in it, or a session. The server
    /// says what that takes along, and it can be undone for `undo_for_ms`.
    #[must_use]
    pub const fn close(target: CloseTarget, undo_for_ms: u32) -> Self {
        Self(Op::Close {
            target,
            undo_for_ms,
            only_if_empty: false,
            force: false,
        })
    }

    /// Close it only if nothing in it runs.
    #[must_use]
    pub const fn close_if_empty(target: CloseTarget) -> Self {
        Self(Op::Close {
            target,
            undo_for_ms: 0,
            only_if_empty: true,
            force: false,
        })
    }

    /// Close it now and kill what does not stop.
    #[must_use]
    pub const fn kill(target: CloseTarget) -> Self {
        Self(Op::Close {
            target,
            undo_for_ms: 0,
            only_if_empty: false,
            force: true,
        })
    }

    /// Undo a close; the newest one if left out.
    #[must_use]
    pub const fn undo_close(close: Option<OperationId>) -> Self {
        Self(Op::UndoClose { close })
    }

    /// Undo an earlier change.
    #[must_use]
    pub const fn undo(original: OperationId) -> Self {
        Self(Op::Undo { original })
    }
}
