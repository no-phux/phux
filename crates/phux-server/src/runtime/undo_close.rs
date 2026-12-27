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

mod across_upgrade;

#[cfg(test)]
#[path = "undo_close_tests.rs"]
mod tests;
