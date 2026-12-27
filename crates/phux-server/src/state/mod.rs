//! Server-side state shared by the listener loop and per-client tasks.
//!
//! [`ServerState`] groups the session registry, attached clients, per-pane
//! subscribers, the event journal, metadata, leases, and process-level
//! bookkeeping into internal tables (each file below documents its own).
//! Client input does not pass through here; it goes to the pane actors.
//!
//! The server is one current-thread runtime with a `LocalSet` (ADR-0003,
//! ADR-0014). `ServerState` sits behind `Arc<Mutex<_>>` because it holds
//! `Send` handles and is used in a few sync contexts; critical sections are
//! short and never `.await` with the lock held.

mod app_slots;
mod approvals;
mod bindings;
mod blocks;
mod client;
mod client_table;
mod conditional_kill;
mod config;
mod construct;
mod controller;
pub(crate) mod credentials;
mod cwd;
mod delegations;
mod events;
mod federation;
mod hook_dispatch;
mod id_space;
mod journal;
mod lease_table;
mod leases;
mod legacy_snapshot;

mod lifecycle_state;
mod metadata;
mod notes;
mod org;
mod plugin_startup;
mod policy;
mod reap;
mod registration;
pub(crate) mod remote_listeners;
mod resolve;
mod resource_table;
mod retained;
mod roles;
mod session_table;
mod sessions;
mod sized_by;
mod snapshot;
pub(crate) mod unseen;
pub(crate) mod upgrade_blob;
mod viewport;

pub use client::ClientId;
pub use config::ApprovalLimits;
pub(crate) use journal::now_unix_ms;
pub(crate) use retained::RetainPolicy;
// The mailbox payloads live in `crate::mailbox` so `state` and the actor
// share them without depending on each other.
pub use crate::mailbox::Outbound;
pub(crate) use org::OsKeys;
pub use org::now_stamp;
pub(crate) use registration::ResourceRegistrationError;
pub(crate) use upgrade_blob::RebuildError;

#[cfg(test)]
mod tests;
