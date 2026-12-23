//! Server, session, and terminal lifecycle integration tests.

#![allow(
    clippy::expect_used,
    clippy::unwrap_used,
    clippy::panic,
    reason = "tests"
)]

mod agent_endpoint;
mod agent_session;
mod ask_surface;
mod attach_roles;
mod common;
mod conditional_kill;
mod crash_restart;
mod document_input;
mod document_lease;
mod documents;
mod fixed_cwd;
mod idempotency;
mod keep_empty;
mod kill_visibility;
mod lease_ttl;
mod mirrors;
mod no_terminal_profile;
mod overlay_startup;
mod plugin_startup;
mod resource_frames;
mod restore_launched;
mod retain_on_exit;
mod retain_placed;
mod server_lifecycle;
mod since_agent;
mod spawn_size;
mod spawn_terminal;
mod terminal_size;
mod undo_close;
