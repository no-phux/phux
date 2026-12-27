//! Attach, bootstrap, reconnect, transport, and consumer convergence integration tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests"
)]

mod attach_snapshot;
mod attach_targets;
mod attach_terminal_closed;
mod bootstrap_compression;
mod common;
mod concurrent_attach_l2;
mod detach_terminal;
mod end_to_end;
mod hello_survives_detach;
mod lagged_attach_terminal_resync;
mod open_directory;
mod pane_without_history;
mod reattach;
mod release_bootstrap_milestones;
mod ws_attach;
