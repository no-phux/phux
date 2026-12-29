//! Server runtime: accept loops, per-client tasks, and terminal actors.
//!
//! One current-thread tokio executor (ADR-0003) drives a
//! [`tokio::task::LocalSet`] (ADR-0014). The runtime binds the UDS
//! (`docs/protocol.md#transports`) plus any configured remote listeners, and
//! unlinks the socket it bound on shutdown.

use std::time::Duration;

pub(crate) mod checklist;
mod config_sections;
pub mod connections;
pub(crate) mod directory;
pub(crate) mod forward;
pub(crate) mod path_search;
mod process_env;
pub mod revocation;
pub(crate) mod search;
pub(crate) mod upgrade;
pub(crate) mod upload;

mod workload_auth;

pub use config_sections::ConfigSections;
pub(crate) use connections::*;
pub use process_env::ServerEnv;

/// Timeout for the "is the socket still live?" liveness probe used when an
/// existing socket file is encountered during bind.
pub(crate) const STALE_PROBE_TIMEOUT: Duration = Duration::from_millis(50);

mod config;
pub(crate) mod listeners;
pub(crate) mod posture;
mod services;
mod startup;

pub use config::ServerError;
use listeners::DISABLE_AUTO_LISTEN_ENV;
pub(crate) use listeners::Home;
pub(crate) use listeners::{ComesFirst, First};
pub use listeners::{DEFAULT_QUIC_PORT, DEFAULT_WS_PORT};
pub(crate) use listeners::{listening::Listening, one_attach};
pub(crate) use revocation::Watcher;

#[cfg(test)]
mod tests;
