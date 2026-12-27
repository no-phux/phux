//! What `phux status` says of a server and of none.

mod time;

use std::path::Path;
use std::process::ExitCode;

use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};
pub(super) use time::format_utc;

use super::json_err::CliError;

// Feature bits by their `snake_case` name (the `docs/protocol.md` constant
// lower-cased), from the table `--capabilities --json` shares.

/// Version of the `phux status --json` document. Additive fields do not
/// bump it.
pub(crate) const STATUS_SCHEMA_VERSION: u8 = 1;

/// Print that nothing listens there, for `--json`.
pub(crate) fn not_running(err: &CliError, socket_path: &Path) -> ExitCode {
    let printed = crate::output::json(&serde_json::json!({
        "schema_version": STATUS_SCHEMA_VERSION,
        "running": false,
        "socket": socket_path.display().to_string(),
        "error": { "code": err.code, "message": err.message },
        "remedy": err.remedy,
    }));
    if printed == ExitCode::SUCCESS {
        return ExitCode::FAILURE;
    }
    printed
}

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
