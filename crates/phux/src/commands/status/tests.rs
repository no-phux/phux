use crate::commands::json_err::no_server_error;
use std::path::{Path, PathBuf};

use phux_client::attach::AttachError;
use phux_client::state::Degradation;
use phux_protocol::caps::{ServerFeature, ServerFeatureSet};
use phux_protocol::wire::frame::FrameKind;
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};
use phux_protocol::{ResourceId, SessionId, WindowId};

use super::{
    StatusReport, build_report, format_uptime, mode_value, not_running_document, render_human,
    status_document,
};

fn session(name: &str, windows: u16, clients: u16) -> SessionInfo {
    SessionInfo::new(SessionId::new(1), name)
        .with_window_count(windows)
        .with_attached_client_count(clients)
}

/// A fabricated running-server report with two sessions, one satellite
/// Terminal, and fixed paths — the fixture both render tests pin.
fn fabricated() -> StatusReport {
    StatusReport {
        socket: PathBuf::from("/run/phux/phux.sock"),
        pid: Some(4242),
        since_unix_secs: Some(1_754_000_000),
        protocol: (1, 2, 3),
        client_protocol: (1, 2, 3),
        server_version: Some("0.9.0".to_owned()),
        client_version: "0.9.0",
        features: vec!["acknowledged_input", "report_agent_state"],
        sessions: vec![session("scratch", 1, 0), session("work", 3, 2)],
        pane_counts: vec![1, 4],
        satellite_terminals: vec!["build-box/@1".to_owned()],
        unreachable: Vec::new(),
        server_log: PathBuf::from("/state/phux/server.log"),
        client_log_dir: PathBuf::from("/state/phux"),
        keep_awake: None,
        remote: None,
        policy: None,
        hub: None,
        unit_hub: None,
        pane_problem: None,
    }
}

/// The keep-awake field appears only when the server reports the state.
#[test]
fn keep_awake_renders_when_the_server_reports_it() {
    let line = |record: serde_json::Value| {
        let mut report = fabricated();
        report.keep_awake = Some(record);
        let lines = render_human(&report, 0);
        lines
            .iter()
            .find(|line| line.starts_with("Keep awake:"))
            .cloned()
            .unwrap_or_default()
    };
    assert!(
        !render_human(&fabricated(), 0)
            .iter()
            .any(|line| line.starts_with("Keep awake:"))
    );
    for (state, working, expected) in [
        ("on", 2, "Keep awake:     on (2 agents working)"),
        ("on", 0, "Keep awake:     on"),
        ("idle", 0, "Keep awake:     idle"),
        (
            "unavailable",
            1,
            "Keep awake:     unavailable (1 agent working)",
        ),
    ] {
        let record = serde_json::json!({ "state": state, "working": working });
        assert_eq!(line(record), expected);
    }
}

/// The human report, pinned exactly: labelled fields, then the session
/// table (tabs, panes, real client counts) with the satellite panes under
/// it.
#[test]
fn human_render_is_pinned() {
    // now = since + 3h24m, so the uptime is deterministic.
    let lines = render_human(&fabricated(), 1_754_000_000 + 3 * 3600 + 24 * 60);
    assert_eq!(
        lines,
        vec![
            "Server:         running (pid 4242)",
            "Socket:         /run/phux/phux.sock",
            "Serving since:  2025-07-31 22:13:20 UTC (3h 24m, across upgrades)",
            "Protocol:       1.2.3",
            "Clients:        2 attached",
            "Sessions:       2 (+ 1 satellite pane)",
            "Remote:         local socket only",
            "Server log:     /state/phux/server.log",
            "Client logs:    /state/phux/client-<pid>.log",
            "",
            "SESSION  TABS  PANES  CLIENTS",
            "scratch     1      1",
            "work        3      4        2",
            "build-box/@1  satellite pane",
        ]
    );
}

/// A session named with a space stays one cell.
#[test]
fn a_session_name_with_a_space_is_quoted() {
    let mut report = fabricated();
    report.sessions = vec![session("my work", 1, 0)];
    report.pane_counts = vec![1];
    report.satellite_terminals.clear();
    let lines = render_human(&report, 1_754_000_000);
    assert_eq!(lines[lines.len() - 1], "'my work'     1      1");
}

/// The JSON success document, pinned: `schema_version` 1, running true,
/// the protocol triple as an object, summed clients, per-session rows
/// with real counts, the satellite split, the (empty) unreachable list, and
/// both log paths. Features are named in bit order.
#[test]
fn json_render_is_pinned() {
    // Compared as text, so the key order is pinned too.
    assert_eq!(
        status_document(&fabricated()).to_string(),
        serde_json::json!({
            "schema_version": 1,
            "running": true,
            "pid": 4242,
            "socket": "/run/phux/phux.sock",
            "since_unix_secs": 1_754_000_000_i64,
            "protocol": { "major": 1, "minor": 2, "patch": 3 },
            "client_protocol": { "major": 1, "minor": 2, "patch": 3 },
            "server_version": "0.9.0",
            "client_version": "0.9.0",
            "features": ["acknowledged_input", "report_agent_state"],
            "clients": 2,
            "sessions": [
                { "name": "scratch", "windows": 1, "attached_clients": 0 },
                { "name": "work", "windows": 3, "attached_clients": 2 },
            ],
            "satellite_terminals": ["build-box/@1"],
            "unreachable": [],
            "keep_awake": null,
            "machine_policy": null,
            "hub": null,
            "unit_hub": null,
            "remote_listeners": [],
            "logs": { "server": "/state/phux/server.log", "client_dir": "/state/phux" },
        })
        .to_string()
    );
}

#[test]
fn a_skewed_server_reports_its_version_and_the_clients() {
    let mut report = fabricated();
    report.protocol = (1, 0, 0);
    report.client_protocol = (1, 4, 2);
    let lines = render_human(&report, 1_754_000_000);
    assert_eq!(lines[3], "Protocol:       1.0.0 (this client: 1.4.2)");
    let doc = status_document(&report);
    assert_eq!(doc["protocol"]["minor"], 0, "the server's, not ours");
    assert_eq!(doc["client_protocol"]["minor"], 4);
    assert_eq!(doc["client_protocol"]["patch"], 2);
}

/// A server on another release prints both versions; the installer reads
/// them from the JSON document to decide on a hand-over.
#[test]
fn a_server_on_another_release_names_both_versions() {
    let mut report = fabricated();
    report.server_version = Some("0.8.1".to_owned());
    let lines = render_human(&report, 1_754_000_000);
    assert_eq!(lines[4], "Version:        0.8.1 (this client: 0.9.0)");
    let doc = status_document(&report);
    assert_eq!(doc["server_version"], "0.8.1");
    assert_eq!(doc["client_version"], "0.9.0");
}

#[test]
fn degradation_surfaces_in_both_formats() {
    let mut report = fabricated();
    report.unreachable = vec!["satellite build-box is unreachable: link is down".to_owned()];
    let lines = render_human(&report, 1_754_000_000);
    assert!(
        lines.contains(
            &"Partial view:   satellite build-box is unreachable: link is down".to_owned()
        ),
        "human report must name the unreachable satellite: {lines:?}"
    );
    let doc = status_document(&report);
    assert_eq!(
        doc["unreachable"][0],
        "satellite build-box is unreachable: link is down"
    );
}

#[test]
fn unknown_pid_and_since_render_as_unknown() {
    let mut report = fabricated();
    report.pid = None;
    report.since_unix_secs = None;
    let lines = render_human(&report, 0);
    assert_eq!(lines[0], "Server:         running (pid unknown)");
    assert_eq!(lines[2], "Serving since:  unknown");
    let doc = status_document(&report);
    assert!(doc["pid"].is_null());
    assert!(doc["since_unix_secs"].is_null());
}

/// The no-server `--json` answer: `running: false` with the shared
/// contract's `no_server` code and a remedy naming the start commands —
/// the documented stdout shape for a stopped server.
#[test]
fn not_running_document_is_pinned() {
    let refused = AttachError::Io(std::io::Error::from(std::io::ErrorKind::ConnectionRefused));
    let socket = Path::new("/tmp/phux-test.sock");
    let refused = no_server_error(&refused, socket, "status");
    let doc = not_running_document(refused, socket);
    let remedy = doc["remedy"].as_str().unwrap();
    assert!(remedy.contains("`phux server --ensure`") && remedy.contains("phux doctor"));
    assert_eq!(
        doc.to_string(),
        serde_json::json!({
            "schema_version": 1,
            "running": false,
            "socket": "/tmp/phux-test.sock",
            "error": { "code": "no_server", "message": "no server running at /tmp/phux-test.sock" },
            "remedy": remedy,
        })
        .to_string()
    );
}

#[test]
fn build_report_sorts_and_splits() {
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
        .with_sessions(vec![session("beta", 1, 1), session("alpha", 2, 0)])
        .with_resources(vec![
            ResourceInfo::new(ResourceId::local(1), WindowId::new(1), 80, 24),
            ResourceInfo::new(
                ResourceId::satellite("build-box", 1),
                WindowId::new(1),
                80,
                24,
            ),
            // A satellite's surface is a document, not a terminal.
            ResourceInfo::new(
                ResourceId::satellite("build-box", 2),
                WindowId::new(1),
                0,
                0,
            )
            .with_kind(phux_protocol::ResourceKind::PixelSurface),
        ]);
    let degradation = Degradation::from_interleaved(&[FrameKind::Error {
        request_id: None,
        code: phux_protocol::wire::frame::ErrorCode::UnsupportedSatelliteRoute,
        message: "satellite build-box is unreachable".to_owned(),
    }]);
    let report = build_report(
        Path::new("/tmp/s.sock"),
        Some(7),
        Some(1),
        (0, 1, 0),
        ServerFeatureSet::with(&[ServerFeature::Shutdown]),
        &snapshot,
        &degradation,
    );
    let names: Vec<_> = report.sessions.iter().map(|s| s.name.as_str()).collect();
    assert_eq!(names, ["alpha", "beta"]);
    assert_eq!(report.features, ["shutdown"]);
    assert_eq!(report.satellite_terminals.len(), 1);
    assert!(report.satellite_terminals[0].contains("build-box"));
    assert_eq!(
        report.unreachable,
        ["satellite build-box is unreachable".to_owned()]
    );
}

#[test]
fn uptime_renders_two_most_significant_units() {
    assert_eq!(format_uptime(-5), "0s");
    assert_eq!(format_uptime(42), "42s");
    assert_eq!(format_uptime(5 * 60 + 12), "5m 12s");
    assert_eq!(format_uptime(3 * 3600 + 24 * 60), "3h 24m");
    assert_eq!(format_uptime(2 * 86_400 + 3 * 3600 + 60), "2d 3h");
}

#[test]
fn the_remote_line_names_listeners_and_relays() {
    use phux_protocol::wire::{RemoteListenerSlot, RemoteListenerTransport, RemoteListenersReport};
    let mut report = fabricated();
    report.remote = Some(RemoteListenersReport::new().with_listeners(vec![
        RemoteListenerSlot::bound(RemoteListenerTransport::Quic, "0.0.0.0:8788"),
        RemoteListenerSlot::relay_down("relay.example:4433", Some("timed out".to_owned())),
    ]));
    let lines = render_human(&report, 1_754_000_000);
    assert!(
        lines.contains(
            &"Remote:         quic 0.0.0.0:8788, relay relay.example:4433 redialing (timed out)"
                .to_owned()
        ),
        "{lines:#?}"
    );
    let doc = status_document(&report);
    assert_eq!(doc["remote_listeners"][1]["transport"], "relay");
}

/// Under a machine policy, status names who manages it and what it turns
/// off, and says why nothing remote listens.
#[test]
fn a_machine_policy_shows_who_and_what_is_off() -> Result<(), Box<dyn std::error::Error>> {
    let mut report = fabricated();
    report.policy = Some(crate::commands::policy::policy_from(
        "allow-remote = false\nmanaged-by = \"Example IT\"\n",
    )?);
    let lines = render_human(&report, 0);
    let field = |name: &str| lines.iter().find(|line| line.starts_with(name)).cloned();
    assert_eq!(
        field("Remote:").as_deref(),
        Some("Remote:         local socket only; the machine policy turns off remote access")
    );
    assert_eq!(
        field("Policy:").as_deref(),
        Some(
            "Policy:         managed by Example IT; turns off remote access, pairing and \
             relaying (`phux policy`)"
        )
    );
    let doc = status_document(&report);
    assert_eq!(doc["machine_policy"]["managed_by"], "Example IT");
    assert_eq!(
        doc["machine_policy"]["features"]["remote"]["allowed"],
        false
    );
    assert!(status_document(&fabricated())["machine_policy"].is_null());
    Ok(())
}

/// The service unit and the running server disagree on `--hub` (phux-x1vce):
/// status says which way and that a restart applies it.
#[test]
fn mode_row_flags_a_hub_mismatch_with_the_unit() {
    let row = |hub, unit| mode_value(Some(hub), Some(unit)).unwrap_or_default();
    assert!(
        row(false, true).contains("phux host enable"),
        "{}",
        row(false, true)
    );
    assert!(
        row(true, false).contains("goes off at the next restart"),
        "{}",
        row(true, false)
    );
    assert_eq!(mode_value(Some(true), Some(true)).as_deref(), Some("hub"));
    assert_eq!(mode_value(Some(true), None).as_deref(), Some("hub"));
    assert_eq!(mode_value(Some(false), Some(false)), None);
    assert_eq!(mode_value(Some(false), None), None);
    assert_eq!(
        mode_value(None, Some(true)),
        None,
        "unknown argv says nothing"
    );
}
