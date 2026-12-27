//! Server-side connections: accept, authenticate, dispatch, and publish replies.
//!
//! This is the daemon's handling of connected peers. Client dialing, reconnect
//! policy, and UI orchestration belong to `phux-client-runtime`.
//! Each private module owns its implementation and imports its dependencies;
//! only the server operations below are shared with the rest of the runtime.

mod commands;
pub(in crate::runtime) mod dispatch;
mod frames;
pub(in crate::runtime) mod hello;
#[cfg(any(test, feature = "testing"))]
pub mod key_path;
mod lifecycle;
mod metadata_mutation;
mod metadata_read;
pub(in crate::runtime) mod metadata_subscriptions;
mod move_resource;
pub(in crate::runtime) mod plumbing;
pub(in crate::runtime) mod resource_frames;
mod session_create;
mod streams;
mod typed;
mod unsupported;
mod writer;

pub(crate) mod pane_events;
pub mod pane_exit;
pub mod socket;
mod socket_heal;

#[cfg(test)]
pub(super) use dispatch::handle_client;
pub(crate) use lifecycle::note_accept_error;
#[cfg(test)]
pub(crate) use plumbing::abort_output_pumps;

#[cfg(test)]
mod fatal_preflight_close_tests;
#[cfg(test)]
mod metadata_tests;
#[cfg(test)]
mod writer_close_tests;
