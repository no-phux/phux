//! Server runtime: accept loops, per-client tasks, and terminal actors.
//!
//! One current-thread tokio executor (ADR-0003) drives a
//! [`tokio::task::LocalSet`] (ADR-0014). The runtime binds the UDS
//! (`docs/protocol.md#transports`) plus any configured remote listeners, and
//! unlinks the socket it bound on shutdown.

use crate::state::Outbound;
use phux_protocol::wire::frame::{ErrorCode, FrameKind};
use std::time::Duration;
use tracing::trace;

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
pub mod idempotent_create;
mod installed_agents;
pub mod keyed_ops;
pub(crate) mod open_url;
pub mod operation_dedupe;
pub(crate) mod organization;
pub(crate) mod path_search;
mod peer_pane;
pub mod perf_control;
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
pub(crate) use whoami::route_for;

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

pub(crate) use commands::*;
pub use config_sections::ConfigSections;
pub(crate) use connections::*;
pub use process_env::ServerEnv;
pub use standing::{MirrorSource, Slot as MirrorSlot, StandingEntries};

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

pub use config::{
    MAX_SOCKET_PATH_LEN, RuntimeFlags, ServerConfig, ServerError, validate_socket_path_len,
};
use listeners::DISABLE_AUTO_LISTEN_ENV;
pub(crate) use listeners::Home;
#[cfg(feature = "line2")]
pub(crate) use listeners::Waits;
#[cfg(test)]
use listeners::remote::build_quic_listener_for;
use listeners::remote::remote_certificate;
#[cfg(feature = "line2")]
pub(crate) use listeners::two::Listening;
#[cfg(all(test, feature = "line2"))]
pub(crate) use listeners::{AutoOverlayPorts, serve_auto_overlay_listeners};
pub use listeners::{DEFAULT_QUIC_PORT, DEFAULT_WS_PORT};
#[cfg(test)]
use phux_protocol::wire::ListenerDisabledReason;
#[cfg(all(test, feature = "line2"))]
pub(crate) use posture::auto_overlay_allowed;
#[cfg(feature = "line2")]
pub(crate) use revocation::Watcher;
pub use server::ServerRuntime;

/// The wire form of a server-local client id, saturating at `u32::MAX`.
pub(crate) fn wire_client(client_id: crate::state::ClientId) -> phux_protocol::ids::ClientId {
    phux_protocol::ids::ClientId::new(u32::try_from(client_id.0).unwrap_or(u32::MAX))
}

/// The content stream a client's frames ride when it negotiated none.
pub(crate) const fn stream_id_from(raw: u64) -> phux_protocol::ids::StreamId {
    match phux_protocol::ids::StreamId::new(raw.saturating_add(1)) {
        Some(id) => id,
        None => unreachable!(),
    }
}

/// Queue an `ERROR` frame on `out_tx`.
pub(crate) async fn send_error(
    out_tx: &tokio::sync::mpsc::Sender<Outbound>,
    code: ErrorCode,
    message: &str,
) {
    if out_tx
        .send(Outbound::Frame(FrameKind::Error {
            request_id: None,
            code,
            message: message.to_owned(),
        }))
        .await
        .is_err()
    {
        trace!(?code, "ERROR send dropped: writer gone");
    }
}

#[cfg(test)]
mod tests;
