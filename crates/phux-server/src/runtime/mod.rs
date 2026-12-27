//! Server runtime: accept loops, per-client tasks, and terminal actors.
//!
//! One current-thread tokio executor (ADR-0003) drives a
//! [`tokio::task::LocalSet`] (ADR-0014). The runtime binds the UDS
//! (`docs/protocol.md#transports`) plus any configured remote listeners, and
//! unlinks the socket it bound on shutdown.

use std::time::Duration;

#[cfg(test)]
mod actor_conformance;
mod agent_endpoint;
mod api;
pub use api::public_api_operations;
pub(crate) mod apps;
pub(crate) mod checklist;
pub(crate) mod clipboard;
mod command_tasks;
pub mod commands;
pub(crate) mod committed_close;
mod config_sections;
pub mod connections;
mod credentials;
pub mod delegation;
pub(crate) mod directory;
mod ephemeral_listener;
pub(crate) mod forward;
pub(crate) mod idempotent_create;
mod installed_agents;
pub(crate) mod keyed_ops;
pub(crate) mod open_url;
pub(crate) mod operation_dedupe;
pub(crate) mod organization;
pub(crate) mod path_search;
mod peer_pane;
pub(crate) mod perf_control;
/// Shared per-generation state both pane output pumps enforce.
mod privacy;
mod process_env;
mod pump;
mod reply;
mod resume;
pub mod revocation;
#[cfg(test)]
mod revocation_conformance;
pub(crate) mod search;
pub(crate) mod session_attach;
pub(crate) mod spawn;
#[cfg(test)]
pub(crate) use session_attach::prepare::prepare_attach;
pub(crate) mod undo_close;
pub(crate) mod upgrade;
mod whoami;

#[cfg(test)]
mod approval_matrix;
mod approvals;
mod dispatch_guard;
#[cfg(test)]
mod org_scale_tests;
#[cfg(test)]
mod scope_matrix;
#[cfg(test)]
pub(crate) mod test_support;
mod workload_auth;

pub use config_sections::ConfigSections;
pub(crate) use connections::*;
pub use process_env::ServerEnv;
pub use standing::Slot as MirrorSlot;

/// Timeout for the "is the socket still live?" liveness probe used when an
/// existing socket file is encountered during bind.
pub(crate) const STALE_PROBE_TIMEOUT: Duration = Duration::from_millis(50);

mod config;
mod listeners;
mod posture;
mod server;
mod services;
pub(crate) mod spawn_reply;
pub(crate) mod standing;
mod startup;

pub(crate) use config::{RuntimeFlags, ServerConfig};
pub use config::{ServerError, validate_socket_path_len};
use listeners::DISABLE_AUTO_LISTEN_ENV;
pub(crate) use listeners::Home;
pub(crate) use listeners::Waits;
#[cfg(test)]
use listeners::remote::build_quic_listener_for;
pub(crate) use listeners::two::Listening;
#[cfg(test)]
pub(crate) use listeners::{AutoOverlayPorts, serve_auto_overlay_listeners};
pub use listeners::{DEFAULT_QUIC_PORT, DEFAULT_WS_PORT};
#[cfg(test)]
use phux_protocol::wire::ListenerDisabledReason;
#[cfg(test)]
pub(crate) use posture::auto_overlay_allowed;
pub(crate) use revocation::Watcher;

#[cfg(test)]
mod tests;
