use serde_json::json;

use super::*;

/// Pins the whole `phux ls --json` shape: every key, `null` rather than
/// omitted optionals, and empty-but-present `unreachable`.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "one literal per side of the contract"
)]
fn serializes_to_the_stable_json_shape() {
    let list = SessionListJson::new(vec![SessionJson {
        name: "work".to_owned(),
        windows: 3,
        attached: true,
        attached_clients: 2,
        keep_empty: false,
        empty: false,
        lifetime: Some(SessionLifetime::Persistent),
        members: 4,
        exec: ExecCounts {
            running: 3,
            completed: 1,
            ..ExecCounts::default()
        },
        project: Some(crate::project_identity::SessionProject {
            id: "github.com/no-phux/phux".to_owned(),
            name: "phux".to_owned(),
            checkout: "/w/phux-feat".to_owned(),
            branch: Some("feat".to_owned()),
            linked_worktree: true,
            host: Some("mini".to_owned()),
        }),
        project_link: Some("phux".to_owned()),
        key: Some("0123456789ABCDEFGHJKMNPQRS".to_owned()),
        touched: None,
        panes: None,
    }])
    .with_terminals(vec!["@7".to_owned(), "@9".to_owned()])
    .with_resources(vec![
        ResourceJson {
            id: "@7".to_owned(),
            kind: "terminal".to_owned(),
            name: None,
            parent: None,
            lifecycle: "exited".to_owned(),
            exit: Some(ResourceExitJson {
                status: Some(42),
                signal: None,
                reason: Some("exited".to_owned()),
                exited_at_ms: 10,
                retained_until_ms: 20,
            }),
            producer: None,
            control: None,
            key: Some("0123456789ABCDEFGHJKMNPQRT".to_owned()),
            unseen: Some("finished".to_owned()),
            process: None,
        },
        ResourceJson {
            id: "@9".to_owned(),
            kind: "agent_session".to_owned(),
            name: None,
            parent: Some("@7".to_owned()),
            lifecycle: "running".to_owned(),
            exit: None,
            producer: None,
            control: None,
            key: None,
            unseen: None,
            process: None,
        },
    ])
    .with_hosts(vec![
        HostJson {
            host: None,
            local: true,
            reachable: true,
            unreachable: None,
            sessions: vec![HostSessionJson {
                name: "work".to_owned(),
                id: 1,
                windows: 3,
                panes: 4,
                attached: true,
                attached_clients: 2,
                active_terminal: Some("@3".to_owned()),
            }],
        },
        HostJson {
            host: Some("down".to_owned()),
            local: false,
            reachable: false,
            unreachable: Some("satellite down is unreachable".to_owned()),
            sessions: Vec::new(),
        },
    ])
    .with_hosts_complete(true);

    assert_eq!(
        serde_json::to_value(&list).expect("serialize"),
        json!({
            "schema_version": 4,
            "sessions": [{
                "name": "work", "windows": 3, "attached": true,
                "attached_clients": 2, "keep_empty": false, "empty": false,
                "lifetime": "persistent", "members": 4,
                "exec": {
                    "dormant": 0, "starting": 0, "running": 3, "stopping": 0,
                    "completed": 1, "failed": 0, "lost": 0, "abandoned": 0
                },
                "project": {
                    "id": "github.com/no-phux/phux", "name": "phux",
                    "checkout": "/w/phux-feat", "branch": "feat",
                    "linked_worktree": true, "host": "mini"
                },
                "project_link": "phux",
                "key": "0123456789ABCDEFGHJKMNPQRS"
            }],
            "terminals": ["@7", "@9"],
            "unreachable": [],
            "resources": [
                {
                    "id": "@7", "kind": "terminal", "parent": null, "lifecycle": "exited",
                    "exit": {
                        "status": 42, "signal": null, "reason": "exited",
                        "exited_at_ms": 10, "retained_until_ms": 20
                    },
                    "key": "0123456789ABCDEFGHJKMNPQRT",
                    "unseen": "finished"
                },
                {
                    "id": "@9", "kind": "agent_session", "parent": "@7",
                    "lifecycle": "running", "exit": null, "key": null
                }
            ],
            "hosts": [
                {
                    "host": null, "local": true, "reachable": true, "unreachable": null,
                    "sessions": [{
                        "name": "work", "id": 1, "windows": 3, "panes": 4,
                        "attached": true, "attached_clients": 2, "active_terminal": "@3"
                    }]
                },
                {
                    "host": "down", "local": false, "reachable": false,
                    "unreachable": "satellite down is unreachable", "sessions": []
                }
            ],
            "hosts_complete": true
        })
    );
}

/// Payloads from an older `phux` without the additive keys still read,
/// with fail-safe defaults.
#[test]
fn older_payloads_deserialize_with_defaults() {
    let old: SessionListJson = serde_json::from_value(json!({
        "schema_version": 1,
        "sessions": [{ "name": "work", "windows": 3, "attached": true }]
    }))
    .expect("older payloads remain deserializable");
    assert_eq!(old.sessions[0].attached_clients, 0);
    assert_eq!(old.sessions[0].lifetime, None);
    assert_eq!(old.sessions[0].members, 0);
    assert_eq!(old.sessions[0].exec, ExecCounts::default());
    assert_eq!(old.sessions[0].key, None);
    assert!(old.terminals.is_empty() && old.unreachable.is_empty());
    assert!(old.resources.is_empty() && old.hosts.is_empty());
    assert!(!old.hosts_complete);

    let resource: ResourceJson = serde_json::from_value(json!({ "id": "@3", "kind": "terminal" }))
        .expect("pre-lifecycle payloads remain deserializable");
    assert_eq!(resource.lifecycle, "running");
    assert!(resource.exit.is_none());
    assert!(resource.key.is_none());
    assert!(resource.process.is_none());
}

/// `process` keeps three answers apart: not asked (omitted), unreadable
/// (`null`), and read (the object, an exited pane's carrying `exit`).
#[test]
fn process_tells_unreadable_from_absent_and_round_trips() {
    let row = |process| ResourceJson {
        id: "@3".to_owned(),
        kind: "terminal".to_owned(),
        name: None,
        parent: None,
        lifecycle: "running".to_owned(),
        exit: None,
        producer: None,
        control: None,
        key: None,
        unseen: None,
        process,
    };
    let read = Some(crate::process::TerminalProcessState::default());
    for process in [None, Some(None), Some(read)] {
        let Ok(value) = serde_json::to_value(row(process.clone())) else {
            panic!("serialize {process:?}");
        };
        match &process {
            None => assert!(value.get("process").is_none(), "{value}"),
            Some(None) => assert!(value["process"].is_null(), "{value}"),
            Some(Some(_)) => assert!(value["process"].is_object(), "{value}"),
        }
        let back = serde_json::from_value::<ResourceJson>(value).ok();
        assert_eq!(back.map(|row| row.process), Some(process));
    }
}
