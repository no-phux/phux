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

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use mode::mode_value;
use phux_client::agent::document::V1;
use phux_client::attach::AttachError;
use phux_client::attach::connection::Connection;
use phux_client::diagnostics::{
    RunningStatus, StatusDocument, StatusError, StatusLogs, StatusSession, StoppedStatus,
};
use phux_client::state::Degradation;
use phux_config::socket::default_socket_path;
use phux_protocol::PROTOCOL_VERSION;
use phux_protocol::caps::{ServerFeature, ServerFeatureSet};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};

use phux_config::machine_policy::Feature;

use crate::commands::{cli_runtime, json_err};
use crate::human::{Row, Table, key_values, name_cell};
// Feature bits by their `snake_case` name (the `docs/protocol.md` constant
// lower-cased), from the table `--capabilities --json` shares.

/// Version of the `phux status --json` document. Additive fields do not
/// bump it.
pub(crate) const STATUS_SCHEMA_VERSION: u8 = 1;

/// Everything one `phux status` reports, collected before any rendering.
#[derive(Debug)]
pub(crate) struct StatusReport {
    /// The socket the report describes.
    socket: PathBuf,
    /// Server pid from the UDS peer credentials; `None` when the platform
    /// exposes no pid on the socket.
    pid: Option<i32>,
    /// Socket bind time (the socket file's mtime), seconds since the epoch;
    /// `None` when the file cannot be statted.
    since_unix_secs: Option<i64>,
    /// The protocol version triple the server answered `HELLO_OK` with. On
    /// the same major it may be older or newer than [`Self::client_protocol`].
    protocol: (u16, u16, u16),
    /// This client's own protocol triple, [`phux_protocol::PROTOCOL_VERSION`].
    client_protocol: (u16, u16, u16),
    /// The running server's release, from its start record
    /// ([`phux_server::health::running_version`]); `None` when unrecorded.
    server_version: Option<String>,
    /// This client's own release.
    client_version: &'static str,
    /// The additive server features `HELLO_OK` advertised, as their
    /// `snake_case` names — the capability probe for callers that cannot speak
    /// the wire themselves.
    features: Vec<&'static str>,
    /// Hub-local sessions, name-sorted (the `phux ls` order).
    sessions: Vec<SessionInfo>,
    /// Each of [`Self::sessions`]' pane count, in the same order.
    pane_counts: Vec<usize>,
    /// Formatted ids of satellite Terminals — panes that exist on federated
    /// satellites and cannot be joined to hub-local sessions.
    satellite_terminals: Vec<String>,
    /// Per-satellite degradation notices; empty means the view is complete.
    unreachable: Vec<String>,
    /// The canonical server log path.
    server_log: PathBuf,
    /// The directory holding the per-pid `client-<pid>.log` files.
    client_log_dir: PathBuf,
    /// The server's keep-awake record (`phux_server::keep_awake::STATUS_KEY`);
    /// `None` when `defaults.keep-awake` is `off` or the server predates it.
    keep_awake: Option<serde_json::Value>,
    /// How the server is reached off this machine: its remote listeners and
    /// relay tunnels. `None` when it reports none.
    remote: Option<RemoteListenersReport>,
    /// This machine's policy, read by the client (same machine as the
    /// server); `None` in reports built without one.
    policy: Option<phux_config::machine_policy::MachinePolicy>,
    /// Whether the running server is a federation hub, from the key it
    /// publishes; `None` only in fabricated reports.
    hub: Option<bool>,
    /// Whether this socket's service unit starts its server with `--hub`;
    /// `None` when no unit supervises this socket.
    unit_hub: Option<bool>,
}

/// `phux status` — report the running server: pid, up-since, protocol,
/// clients, sessions, logs. Does not auto-start a server.
pub(crate) fn run_status(json: bool, socket: Option<PathBuf>) -> ExitCode {
    let socket_path = socket.unwrap_or_else(default_socket_path);
    let rt = match cli_runtime() {
        Ok(rt) => rt,
        Err(code) => return code,
    };
    match rt.block_on(collect(&socket_path)) {
        Ok(report) => {
            if json {
                print_json(&report)
            } else {
                for line in render_human(&report, now_unix_secs()) {
                    outln!("{line}");
                }
                ExitCode::SUCCESS
            }
        }
        Err(err) => report_failure(json, &err, &socket_path),
    }
}

/// Gather every fact of the report over one connection: peer pid at connect,
/// then the `HELLO` probe, then `GET_STATE` — the attach path's own frame
/// order, so any server that can attach a client can answer this.
async fn collect(socket_path: &Path) -> Result<StatusReport, AttachError> {
    let mut conn = Connection::connect(socket_path).await?;
    let pid = conn.peer_pid();
    let protocol = phux_client::state::probe_hello(&mut conn).await?;
    let features = phux_client::state::probe_hello_features(&mut conn)
        .await?
        .unwrap_or_default();
    let view = phux_client::session_list::window_view(&mut conn).await?;
    let mut published = phux_client::global_metadata::read(
        &mut conn,
        &[
            phux_server::keep_awake::STATUS_KEY,
            phux_server::hub::HUB_STATUS_KEY,
        ],
    )
    .await?
    .into_iter();
    let keep_awake = published.next().flatten();
    let hub = published.next().flatten();
    drop(conn);
    let (snapshot, degradation) = view.into_parts();
    let mut report = build_report(
        socket_path,
        pid,
        socket_mtime_unix_secs(socket_path),
        protocol,
        features,
        &snapshot,
        &degradation,
    );
    report.server_version = phux_server::health::running_version();
    report.policy = Some(phux_config::machine_policy::MachinePolicy::read());
    // Absent on a server that is not a hub, and on one older than the key.
    report.hub = Some(hub.is_some());
    report.unit_hub = crate::commands::service::unit_starts_hub(socket_path);
    // An absent, refused or unreadable value reads as "not reported".
    report.keep_awake = keep_awake.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    Ok(report)
}

/// Assemble the [`StatusReport`] from its collected parts. Split from
/// [`collect`] so tests can fabricate reports without a socket.
fn build_report(
    socket_path: &Path,
    pid: Option<i32>,
    since_unix_secs: Option<i64>,
    protocol: (u16, u16, u16),
    features: ServerFeatureSet,
    snapshot: &SessionSnapshot,
    degradation: &Degradation,
) -> StatusReport {
    let mut sessions = snapshot.sessions.clone();
    sessions.sort_by(|a, b| a.name.cmp(&b.name));
    let pane_counts = sessions
        .iter()
        .map(|s| phux_client::resource::terminals_in(snapshot, s.id).count())
        .collect();
    let satellite_terminals = snapshot
        .resources
        .iter()
        .filter(|pane| pane.id.host().is_some() && pane.kind.is_terminal())
        .map(|pane| phux_client::selector::format_terminal_id(&pane.id))
        .collect();
    StatusReport {
        socket: socket_path.to_path_buf(),
        pid,
        since_unix_secs,
        protocol,
        client_protocol: (
            PROTOCOL_VERSION.major,
            PROTOCOL_VERSION.minor,
            PROTOCOL_VERSION.patch,
        ),
        server_version: None,
        client_version: env!("PHUX_VERSION_LABEL"),
        features: features.iter().map(ServerFeature::snake_name).collect(),
        sessions,
        pane_counts,
        satellite_terminals,
        unreachable: degradation.notices().to_vec(),
        server_log: phux_config::instance::server_log_path(),
        client_log_dir: phux_config::instance::state_dir(),
        keep_awake: None,
        remote: snapshot.listeners().cloned(),
        policy: None,
        hub: None,
        unit_hub: None,
    }
}

/// `quic 0.0.0.0:8788, relay relay.example:4433 redialing (…)`, or
/// `local socket only` when nothing reaches the server from off this
/// machine.
fn remote_value(report: Option<&RemoteListenersReport>) -> String {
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
        return format!("{transport} {addr}");
    }
    format!("{transport} {addr} {}", slot.unbound_label())
}

/// `on (2 agents working)` / `idle` / `unavailable`, from the server's
/// keep-awake record.
fn keep_awake_value(record: &serde_json::Value) -> String {
    let state = record["state"].as_str().unwrap_or("unknown");
    match record["working"].as_u64() {
        Some(n) if n > 0 && state != "idle" => {
            let plural = if n == 1 { "" } else { "s" };
            format!("{state} ({n} agent{plural} working)")
        }
        _ => state.to_owned(),
    }
}

/// The socket file's mtime as Unix seconds — the moment the listener bound
/// it, which is the server's up-since. `None` when the stat fails.
fn socket_mtime_unix_secs(socket_path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(socket_path)
        .and_then(|m| m.modified())
        .ok()?;
    let secs = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    i64::try_from(secs).ok()
}

/// Wall-clock now as Unix seconds, for the uptime arithmetic.
fn now_unix_secs() -> i64 {
    jiff::Timestamp::now().as_second()
}

/// Clients attached across all sessions — the summed real counts the wire
/// carries, not a boolean.
fn total_clients(sessions: &[SessionInfo]) -> u32 {
    sessions
        .iter()
        .map(|s| u32::from(s.attached_client_count))
        .sum()
}

/// The human report: labelled fields, then the session table with the
/// satellite panes under it.
fn render_human(report: &StatusReport, now_unix_secs: i64) -> Vec<String> {
    let mut lines = key_values(&fields(report, now_unix_secs));
    let mut table = Table::new(&["SESSION", "TABS", "PANES", "CLIENTS"])
        .right(1)
        .right(2)
        .right(3);
    for (session, panes) in report.sessions.iter().zip(&report.pane_counts) {
        table.row([
            name_cell(&session.name),
            session.window_count.to_string(),
            panes.to_string(),
            crate::commands::ls::clients_cell(session.attached_client_count),
        ]);
    }
    table.extend(
        report
            .satellite_terminals
            .iter()
            .map(|pane| Row::line(format!("{pane}  satellite pane"))),
    );
    if !table.is_empty() {
        lines.push(String::new());
        lines.extend(table.lines());
    }
    lines
}

/// The labelled fields above the session table. `Serving since` is when
/// the server bound its socket, which a graceful upgrade keeps; `phux perf`
/// reports the current process's uptime instead, which an upgrade resets.
fn fields(report: &StatusReport, now_unix_secs: i64) -> Vec<(&'static str, String)> {
    let pid = report
        .pid
        .map_or_else(|| "unknown".to_owned(), |pid| pid.to_string());
    let mut fields = vec![
        ("Server", format!("running (pid {pid})")),
        ("Socket", report.socket.display().to_string()),
        (
            "Serving since",
            report.since_unix_secs.map_or_else(
                || "unknown".to_owned(),
                |secs| {
                    format!(
                        "{} ({}, across upgrades)",
                        format_utc(secs),
                        format_uptime(now_unix_secs.saturating_sub(secs))
                    )
                },
            ),
        ),
        (
            "Protocol",
            protocol_value(report.protocol, report.client_protocol),
        ),
    ];
    if let Some(theirs) = report
        .server_version
        .as_deref()
        .filter(|theirs| *theirs != report.client_version)
    {
        fields.push((
            "Version",
            format!("{theirs} (this client: {})", report.client_version),
        ));
    }
    fields.push((
        "Clients",
        format!("{} attached", total_clients(&report.sessions)),
    ));
    let sessions = if report.satellite_terminals.is_empty() {
        report.sessions.len().to_string()
    } else {
        let n = report.satellite_terminals.len();
        let plural = if n == 1 { "" } else { "s" };
        format!("{} (+ {n} satellite pane{plural})", report.sessions.len())
    };
    fields.push(("Sessions", sessions));
    for notice in &report.unreachable {
        fields.push(("Partial view", notice.clone()));
    }
    if let Some(mode) = mode_value(report.hub, report.unit_hub) {
        fields.push(("Mode", mode));
    }
    let mut remote = remote_value(report.remote.as_ref());
    let policy = report.policy.as_ref();
    if report
        .remote
        .as_ref()
        .is_none_or(|r| r.listeners.is_empty())
        && policy.is_some_and(|policy| policy.lock(Feature::Remote).is_some())
    {
        remote.push_str("; the machine policy turns off remote access");
    }
    fields.push(("Remote", remote));
    if let Some(summary) = policy.and_then(crate::commands::policy::summary) {
        fields.push(("Policy", summary));
    }
    if let Some(record) = &report.keep_awake {
        fields.push(("Keep awake", keep_awake_value(record)));
    }
    fields.push(("Server log", report.server_log.display().to_string()));
    fields.push((
        "Client logs",
        report
            .client_log_dir
            .join("client-<pid>.log")
            .display()
            .to_string(),
    ));
    fields
}

/// The server's protocol, naming this client's own version only when the
/// two differ (same major interoperates, so a skew is informational).
fn protocol_value(server: (u16, u16, u16), client: (u16, u16, u16)) -> String {
    let (major, minor, patch) = server;
    let line = format!("{major}.{minor}.{patch}");
    if server == client {
        return line;
    }
    let (major, minor, patch) = client;
    format!("{line} (this client: {major}.{minor}.{patch})")
}

/// `secs` since the epoch as a fixed-format UTC timestamp. UTC rather than
/// local time so the render is deterministic (testable) and greppable across
/// machines; the relative `up ...` beside it is what a human actually reads.
pub(super) fn format_utc(secs: i64) -> String {
    jiff::Timestamp::from_second(secs).ok().map_or_else(
        || "unknown".to_owned(),
        |dt| dt.strftime("%Y-%m-%d %H:%M:%S UTC").to_string(),
    )
}

/// A duration in seconds as the two most significant units: `2d 3h`,
/// `3h 24m`, `5m 12s`, `42s`. Negative (clock skew) clamps to `0s`.
fn format_uptime(secs: i64) -> String {
    let secs = u64::try_from(secs.max(0)).unwrap_or(0);
    let (days, hours, minutes) = (secs / 86_400, (secs % 86_400) / 3_600, (secs % 3_600) / 60);
    match (days, hours, minutes) {
        (0, 0, 0) => format!("{secs}s"),
        (0, 0, m) => format!("{m}m {}s", secs % 60),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// The `--json` success document. `unreachable` is always present — empty
/// when the fleet view is complete — so a consumer reads completeness
/// positively, mirroring `phux ls --json`.
fn status_document(report: &StatusReport) -> serde_json::Value {
    serde_json::json!(StatusDocument::Running(Box::new(RunningStatus {
        schema_version: V1,
        running: true,
        pid: report.pid,
        socket: report.socket.display().to_string(),
        since_unix_secs: report.since_unix_secs,
        protocol: report.protocol.into(),
        client_protocol: report.client_protocol.into(),
        server_version: report.server_version.as_deref(),
        client_version: report.client_version,
        features: &report.features,
        clients: total_clients(&report.sessions),
        sessions: report
            .sessions
            .iter()
            .map(|s| StatusSession {
                name: &s.name,
                windows: s.window_count,
                attached_clients: s.attached_client_count,
            })
            .collect(),
        satellite_terminals: &report.satellite_terminals,
        unreachable: &report.unreachable,
        keep_awake: report.keep_awake.as_ref(),
        machine_policy: report
            .policy
            .as_ref()
            .map(crate::commands::policy::document),
        hub: report.hub,
        unit_hub: report.unit_hub,
        remote_listeners: report
            .remote
            .as_ref()
            .map_or(&[][..], |r| r.listeners.as_slice()),
        logs: StatusLogs {
            server: report.server_log.display().to_string(),
            client_dir: report.client_log_dir.display().to_string(),
        },
    })))
}

/// Print the success document on stdout.
fn print_json(report: &StatusReport) -> ExitCode {
    crate::output::json(&status_document(report))
}

/// The `--json` answer when nothing listens: `running: false` on stdout,
/// exit 1, with contract-vocabulary `error` / `remedy` fields.
fn not_running_document(err: &AttachError, socket_path: &Path) -> serde_json::Value {
    let cli_err = json_err::no_server_error(err, socket_path, "status");
    serde_json::json!(StatusDocument::Stopped(StoppedStatus {
        schema_version: V1,
        running: false,
        socket: socket_path.display().to_string(),
        error: StatusError {
            code: cli_err.code,
            message: cli_err.message,
        },
        remedy: cli_err.remedy,
    }))
}

/// Route a collection failure: no server under `--json` is the
/// `running: false` document, no server otherwise is the shared diagnostic, and
/// anything else goes through the error contract. Exit 1 in all cases.
fn report_failure(json: bool, err: &AttachError, socket_path: &Path) -> ExitCode {
    if json && err.is_no_server() {
        let doc = not_running_document(err, socket_path);
        match serde_json::to_string_pretty(&doc) {
            Ok(s) => outln!("{s}"),
            // A Value of strings and numbers cannot fail to serialize; the
            // fallback keeps the failure visible rather than silent.
            Err(_) => error!("no server running at {}", socket_path.display()),
        }
        return ExitCode::from(1);
    }
    json_err::report_no_server(json, err, socket_path, "status")
}

/// Run `phux status` as parsed.
pub(crate) fn run(
    args: crate::commands::StatusArgs,
    socket: Option<std::path::PathBuf>,
) -> ExitCode {
    let crate::commands::StatusArgs { json } = args;
    run_status(json.json, socket)
}

#[cfg(test)]
mod tests;
