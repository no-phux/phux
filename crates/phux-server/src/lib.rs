//! phux server: the daemon side.
//!
//! Owns the canonical state of every session and resource for one user.
//! Hosts an IPC endpoint for clients (see `phux-protocol`) and forwards each
//! resource's output to attached clients as `RESOURCE_OUTPUT` frames per
//! ADR-0013. What a resource is lives in the app that serves its kind: the
//! Terminal kind is `phux-terminal`, over the kind-neutral `phux-resource`
//! substrate.

#![deny(missing_docs)]
#![deny(rustdoc::private_intra_doc_links)]

pub use phux_edge::{
    asked, atomic, audit, auth, connector, hub, owner_dir, telemetry, transport, uplink, workload,
};
pub(crate) use phux_edge::{policy, push};

mod about;
pub use about::privacy::here as permissions_here;
// Unused until lane 3.2 runs the first kind on it.
pub mod creators;
pub mod daemon;
pub mod edge;
pub mod server;
#[cfg(test)]
pub(crate) use phux_edge::test_support;
pub use phux_terminal_api::launch::LaunchCommand;
pub mod hooks;
pub(crate) mod keep_awake;
pub(crate) mod kept_lines;
mod legacy1;
pub mod migrate;
#[cfg(test)]
mod model_walk;
pub mod org_store;
/// Supervised `[[startup]]` sidecars declared by plugins.
pub(crate) mod plugin_startup;
pub mod runtime;
pub(crate) mod ssh_agent;
pub mod state;

/// The substrate every kind shares.
pub use phux_resource as resource;
pub mod upgrade;

pub use hub::{SatelliteSource, SatelliteTarget};
pub use runtime::{ServerEnv, ServerError};
