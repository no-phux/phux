use phux_protocol::{ResourceId, SessionId, WindowId};

use super::*;
use crate::testkit::federated_snapshot;
use phux_protocol::wire::frame::SessionLifetime;

fn session(name: &str, windows: u16, clients: u16) -> SessionInfo {
    SessionInfo::new(SessionId::new(1), name)
        .with_window_count(windows)
        .with_attached_client_count(clients)
}

fn empty_snapshot() -> SessionSnapshot {
    SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(1))
}

/// From a server without lifetimes, `keep_empty` and `empty` are what it
/// reported, and `lifetime` is `null`.
#[test]
fn json_rows_carry_keep_empty_and_empty_from_an_older_server() {
    let snapshot = empty_snapshot();
    let parked = serde_json::to_value(session_json(
        &snapshot,
        None,
        &session("parked", 0, 0).with_keep_empty(true),
    ))
    .expect("serialize");
    assert_eq!(parked["keep_empty"], true);
    assert_eq!(parked["empty"], true);
    assert_eq!(parked["windows"], 0);
    assert_eq!(parked["lifetime"], serde_json::Value::Null);

    let work = serde_json::to_value(session_json(&snapshot, None, &session("work", 2, 1)))
        .expect("serialize");
    assert_eq!(work["keep_empty"], false);
    assert_eq!(work["project"], serde_json::Value::Null);
    assert_eq!(work["empty"], false);
    assert_eq!(work["attached_clients"], 1);
}

/// ADR-0168: a session's project identity rides additively as `project`.
#[test]
fn json_rows_carry_the_project_identity() {
    let snapshot = empty_snapshot();
    let identity = phux_core::project_identity::SessionProject {
        id: "github.com/no-phux/phux".to_owned(),
        name: "phux".to_owned(),
        checkout: "/w/phux-feat".to_owned(),
        branch: Some("feat".to_owned()),
        linked_worktree: true,
        host: Some("mini".to_owned()),
    };
    let info = session("feat", 1, 0).with_attrs(identity.to_attrs());
    let row = serde_json::to_value(session_json(&snapshot, None, &info)).expect("serialize");
    assert_eq!(
        row["project"],
        serde_json::json!({
            "id": "github.com/no-phux/phux",
            "name": "phux",
            "checkout": "/w/phux-feat",
            "branch": "feat",
            "linked_worktree": true,
            "host": "mini",
        })
    );
}

/// Schema 4: lifetime, member count, and execution counts, from the
/// organization records when present and from the snapshot otherwise.
#[test]
fn json_rows_carry_lifetime_members_and_exec_counts() {
    use crate::testkit::OrgFixture;
    use phux_protocol::wire::frame::ExecState;

    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    fixture.resource(work, Some(ExecState::Running));
    fixture.resource(work, Some(ExecState::Completed));
    fixture.resource(work, Some(ExecState::Lost));
    fixture.resource(work, None);
    fixture.session("parked", SessionLifetime::Persistent);
    let snapshot = fixture.snapshot();
    let inventory = fixture.inventory();
    let doc = document(&snapshot, Some(&inventory), &Degradation::default());
    let json = serde_json::to_value(&doc).expect("serialize");
    assert_eq!(json["schema_version"], 4);
    let rows = json["sessions"].as_array().expect("sessions");
    let parked = &rows[0];
    assert_eq!(parked["name"], "parked");
    assert_eq!(parked["lifetime"], "persistent");
    assert_eq!(parked["members"], 0);
    assert_eq!(parked["empty"], true);
    assert_eq!(parked["keep_empty"], true);
    let work = &rows[1];
    assert_eq!(work["members"], 4);
    assert_eq!(work["exec"]["running"], 1);
    assert_eq!(work["exec"]["completed"], 1);
    assert_eq!(work["exec"]["lost"], 1);
    assert_eq!(work["exec"]["dormant"], 1);

    // Without the records: the one executing member the snapshot lists.
    let doc = document(&snapshot, None, &Degradation::default());
    let json = serde_json::to_value(&doc).expect("serialize");
    let work = &json["sessions"][1];
    assert_eq!(work["lifetime"], "persistent");
    assert_eq!(work["members"], 1);
    assert_eq!(work["exec"]["running"], 1);
}

/// Session and resource rows carry the record's full key, the text a
/// workload `session:<key>` / `resource:<key>` scope names, never the
/// `^prefix` the listings print; `null` without organization records.
#[test]
fn json_rows_carry_full_record_keys() {
    use crate::testkit::OrgFixture;

    let mut fixture = OrgFixture::new();
    let work = fixture.session("work", SessionLifetime::Persistent);
    let shell = fixture.shell(work);
    let live = fixture.live(&shell).expect("the shell executes");
    fixture.shell(work);
    let snapshot = fixture.snapshot();
    let mut inventory = fixture.inventory();
    // A repeated live handle must not overwrite the first record's key.
    inventory.resources[1].live = Some(live.clone());
    let doc = document(&snapshot, Some(&inventory), &Degradation::default());
    let session_key = doc.sessions[0].key.clone().expect("session key");
    assert_eq!(session_key, work.to_string());
    assert_eq!(session_key.len(), phux_protocol::ids::KEY_TEXT_LEN);
    assert_eq!(
        phux_protocol::ids::SessionKey::parse(&session_key),
        Some(work),
        "the key round-trips as the text a workload scope names"
    );
    let row = doc
        .resources
        .iter()
        .find(|row| row.id == format_terminal_id(&live))
        .expect("the shell's row");
    assert_eq!(row.key.as_deref(), Some(shell.to_string().as_str()));
    assert_eq!(doc.resources[1].key, None);
    assert_eq!(doc.terminals, [row.id.clone(), doc.resources[1].id.clone()]);

    let doc = document(&snapshot, None, &Degradation::default());
    assert_eq!(doc.sessions[0].key, None);
    assert!(doc.resources.iter().all(|row| row.key.is_none()));
}

/// `--json` gains `hosts` beside `sessions`; `sessions` still lists this
/// host's sessions only, so an existing consumer is unaffected.
#[test]
fn json_hosts_group_by_host_and_leave_sessions_alone() {
    let snapshot = federated_snapshot();
    let doc = document(&snapshot, None, &Degradation::default());
    let groups = &doc.hosts;

    assert_eq!(groups.len(), 3);
    assert_eq!(groups[0].host, None);
    assert!(groups[0].local && groups[0].reachable);
    assert_eq!(groups[0].sessions[0].name, "work");
    assert_eq!(groups[0].sessions[0].panes, 1);
    assert_eq!(groups[0].sessions[0].active_terminal.as_deref(), Some("@7"));

    assert_eq!(groups[1].host.as_deref(), Some("edge"));
    assert!(!groups[1].local && groups[1].reachable);
    let build = &groups[1].sessions[0];
    assert_eq!((build.windows, build.panes), (2, 3));
    assert!(build.attached && build.attached_clients == 1);
    assert_eq!(build.active_terminal.as_deref(), Some("edge/@9"));

    assert_eq!(groups[2].host.as_deref(), Some("down"));
    assert!(!groups[2].reachable);
    assert!(groups[2].sessions.is_empty());
    assert_eq!(
        groups[2].unreachable.as_deref(),
        Some("link is down"),
        "the hub's diagnostic rides with the degraded host"
    );

    let sessions: Vec<String> = serde_json::to_value(&doc).expect("serialize")["sessions"]
        .as_array()
        .expect("sessions")
        .iter()
        .map(|s| s["name"].as_str().expect("name").to_owned())
        .collect();
    assert_eq!(
        sessions,
        vec!["work"],
        "satellite sessions never join the local session list"
    );
}

/// The recency counter rides the row when the server reports it and is
/// omitted otherwise, so older consumers see the same shape.
#[test]
fn json_rows_carry_the_recency_counter() {
    let snapshot = empty_snapshot();
    let row =
        |s: SessionInfo| serde_json::to_value(session_json(&snapshot, None, &s)).expect("json");
    assert_eq!(row(session("a", 1, 0).with_touched(Some(7)))["touched"], 7);
    assert!(row(session("a", 1, 0)).get("touched").is_none());
}
