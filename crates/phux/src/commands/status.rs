//! `phux status` — one glance at the server behind the socket.
//! [`collect`] gathers a [`StatusReport`]; [`render_human`] and
//! [`status_document`] are pure renderers, pinned by unit tests.
//!
//! Sources, with no wire change: pid from the UDS peer credentials; since from
//! the socket file's mtime (survives graceful upgrade); protocol from a real
//! HELLO; clients, sessions, and degradation from `GET_STATE`; log paths from
//! `phux_server::telemetry`; keep-awake from the Global metadata key the
//! server publishes.
//!
//! With no server: the human path prints the shared no-server diagnostic;
//! `--json` answers `{"running": false, ...}` on stdout (exit 1) using the
//! error-contract vocabulary. Failures after connect use the shared emitter.

mod mode;
mod time;

use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};
pub(super) use time::format_utc;

// Feature bits by their `snake_case` name (the `docs/protocol.md` constant
// lower-cased), from the table `--capabilities --json` shares.

/// Version of the `phux status --json` document. Additive fields do not
/// bump it.
pub(crate) const STATUS_SCHEMA_VERSION: u8 = 1;

/// `quic 0.0.0.0:8788, relay relay.example:4433 redialing (…)`, or
/// `local socket only` when nothing reaches the server from off this
/// machine.
pub(super) fn remote_value(report: Option<&RemoteListenersReport>) -> String {
    let rows: Vec<String> =
        report.map_or_default(|report| report.listeners.iter().map(remote_row).collect());
    if rows.is_empty() {
        return "local socket only".to_owned();
    }
    rows.join(", ")
}

/// One listener or relay tunnel: where, and why it is not up when it is not.
fn remote_row(slot: &RemoteListenerSlot) -> String {
    let addr = slot.addr.as_deref().unwrap_or("?");
    let transport = match slot.transport {
        RemoteListenerTransport::Relay => "relay",
        other => other.as_str(),
    };
    if slot.bound {
        let why = slot.stand_in_label();
        let why = why.map_or_default(|why| format!(" {why}"));
        return format!("{transport} {addr}{why}");
    }
    let why = slot.stand_in_label();
    let why = why.map_or_default(|why| format!("{why} "));
    format!("{transport} {addr} {why}{}", slot.unbound_label())
}

/// `on (2 agents working)` / `idle` / `unavailable`, from the server's
/// keep-awake record.
pub(super) fn keep_awake_value(record: &serde_json::Value) -> String {
    let state = record["state"].as_str().unwrap_or("unknown");
    match record["working"].as_u64() {
        Some(n) if n > 0 && state != "idle" => {
            let plural = if n == 1 { "" } else { "s" };
            format!("{state} ({n} agent{plural} working)")
        }
        _ => state.to_owned(),
    }
}

#[cfg(test)]
mod tests;
