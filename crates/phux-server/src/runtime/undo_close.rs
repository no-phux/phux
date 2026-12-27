//! Undo Close (`HOLD_CLOSE`, `REOPEN_CLOSED`): a closed pane, tab or session
//! leaves its session's layout at once, but its processes and scrollback
//! stay for a grace the client chooses, so any client can put it back where
//! it stood. When the grace ends it closes for real through the ordinary
//! close path, which ends the process and drops its buffers; a session through
//! `SESSION_KILL`, unless someone opened a terminal in it since. A pane placed
//! again or moved to another session meanwhile is wanted: its close is off.
//!
//! Closes live in memory. An upgrade carries them ([`carry`]); a server that
//! stops ends every process, so none is left to close.

use phux_core::arrangement::Group;
use phux_core::{ResourceKey, SessionKey};
use tokio::time::Instant;

use crate::state::ClientId;

mod across_upgrade;

/// One close waiting out its grace.
#[derive(Debug, Clone)]
pub(crate) struct HeldClose {
    seq: u64,
    keys: Vec<ResourceKey>,
    session: SessionKey,
    /// The session's groups before the close, to put them back from.
    before: Vec<Group>,
    end_session: bool,
    /// Who asked for this close of a pane or tab, when closing its session
    /// later made it end that too. Undoing the session close brings it back.
    pane_close_by: Option<Closer>,
    /// The held pane that last took input, to make current again.
    recent: Option<ResourceKey>,
    by: Closer,
    /// When its grace ends.
    until: Instant,
}

/// The connection that asked for a close, with who it spoke for then: it may
/// be gone when the wait ends.
#[derive(Debug, Clone)]
struct Closer {
    client: ClientId,
    actor: phux_core::Actor,
}

/// Every close still in its grace, newest last.
#[derive(Debug, Default)]
pub(crate) struct Held {
    next: u64,
    closes: Vec<HeldClose>,
}

#[cfg(test)]
#[path = "undo_close_tests.rs"]
mod tests;
