use phux_config::JoinedAccess;

use super::ops::{Response, answer};
use super::*;

fn folder(name: &str, joined: JoinedAccess, exclude: &[&str]) -> phux_config::ShareEntry {
    phux_config::ShareEntry {
        name: name.to_owned(),
        path: format!("~/phux-shares/{name}"),
        joined,
        exclude: exclude.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[test]
fn implicit_grant_follows_joined_and_exclude_and_ignores_a_missing_marker() {
    let folders = vec![
        folder("notes", JoinedAccess::Rw, &[]),
        folder("notes", JoinedAccess::Ro, &[]),
        folder("my-notes", JoinedAccess::Rw, &[]),
        folder("My_Notes", JoinedAccess::Rw, &[]),
        folder("notes/docs", JoinedAccess::Rw, &[]),
        folder("/notes", JoinedAccess::Rw, &[]),
        folder("notes/", JoinedAccess::Rw, &[]),
        folder("album", JoinedAccess::Ro, &["sandbox"]),
        folder("secret", JoinedAccess::None, &[]),
        folder("Bad", JoinedAccess::Rw, &[]),
    ];
    let grants = implicit_grants("box", &folders);
    assert_eq!(
        grants,
        vec![
            Effective {
                share: "notes".to_owned(),
                prefix: String::new(),
                write: true,
            },
            Effective {
                share: "my-notes".to_owned(),
                prefix: String::new(),
                write: true,
            },
            Effective {
                share: "album".to_owned(),
                prefix: String::new(),
                write: false,
            },
        ]
    );
    for rejected in ["My_Notes", "notes/docs", "/notes", "notes/"] {
        assert!(
            grants.iter().all(|grant| grant.share != rejected),
            "{rejected} is not an implicit grant"
        );
    }
    assert!(
        implicit_grants("sandbox", &folders)
            .iter()
            .all(|grant| grant.share != "album"),
        "an excluded machine does not receive that folder"
    );
    assert!(
        implicit_grants("devbox", &[folder("notes", JoinedAccess::Rw, &["Devbox"])]).is_empty(),
        "exclude = [\"Devbox\"] drops the machine devbox"
    );
    let unmarked = ShareView::unreadable();
    assert!(unmarked.full.is_none());
    let marked = ShareView::from_config(
        &phux_config::ShareCfg {
            entries: folders,
            ..phux_config::ShareCfg::default()
        },
        &[],
    );
    assert_eq!(marked.full.as_ref().map(BTreeSet::len), Some(0));
}

#[test]
fn a_revocation_under_the_share_lock_refuses_the_commit() {
    let door = ShareDoor::default();
    door.set_snapshot(ShareView {
        enabled: true,
        folders: vec![folder("notes", JoinedAccess::Rw, &[])],
        full: Some(BTreeSet::from(["box".to_owned()])),
    });
    let mut live = true;
    let first = door.decide(|_| {
        if live {
            Decision::Commit
        } else {
            Decision::Refused
        }
    });
    assert_eq!(first, Decision::Commit);
    assert_eq!(*door.inner.commits.lock().unwrap(), 1);
    live = false;
    let second = door.decide(|_| {
        if live {
            Decision::Commit
        } else {
            Decision::Refused
        }
    });
    assert_eq!(second, Decision::Refused);
    assert_eq!(
        *door.inner.commits.lock().unwrap(),
        1,
        "a refused re-check does not commit"
    );
}

#[test]
fn an_unmarked_satellite_does_not_get_share_until_patrick_says_so() {
    assert!(!access::legacy_unmarked_satellite_gets_share());
    let folders = vec![folder("notes", JoinedAccess::Rw, &[])];
    let satellites = vec![phux_config::SatelliteConfigEntry {
        name: "box".to_owned(),
        endpoint: "ssh://box".to_owned(),
        enabled: true,
        token_file: None,
        cert_fingerprint: None,
        client_cert: None,
        client_key: None,
        color: None,
        link: None,
    }];
    let view = ShareView::from_config(
        &phux_config::ShareCfg {
            entries: folders,
            ..phux_config::ShareCfg::default()
        },
        &satellites,
    );
    assert!(
        view.full
            .as_ref()
            .is_some_and(|names| !names.contains("box")),
        "an unmarked satellite gets no share while the legacy rule is false"
    );
}

#[test]
fn a_rejected_certificate_does_not_read_the_view() {
    let class = access::LeafClass::Reject;
    let principal = access::view_after_class(class, || panic!("the view was read"));
    assert!(principal.is_err());
}

#[test]
fn disabled_share_refuses_recognized_certificates() {
    let view = || ShareView {
        enabled: false,
        folders: Vec::new(),
        full: Some(BTreeSet::from(["box".to_owned()])),
    };
    for class in [
        access::LeafClass::Share {
            id: "share".to_owned(),
        },
        access::LeafClass::Satellite {
            id: "satellite".to_owned(),
            name: "box".to_owned(),
        },
    ] {
        assert_eq!(
            access::view_after_class(class, view),
            Err("share is disabled")
        );
    }
}

#[test]
fn one_principal_cannot_take_every_feed_slot() {
    let door = ShareDoor::default();
    for _ in 0..feed::PER_PRINCIPAL_FEED_WAITERS {
        assert!(door.acquire_feed("me"));
    }
    assert!(!door.acquire_feed("me"));
    assert!(door.acquire_feed("other"));
}

#[test]
fn a_revoked_grant_is_refused_on_the_feed_read() {
    let pending = Response::bad("not_yet_available");
    let refused = feed::gate_feed(pending, false);
    assert_eq!(refused.error, Some("unauthorized"));
}

#[test]
fn exclude_matches_without_case() {
    let folders = vec![folder("notes", JoinedAccess::Rw, &["Box"])];
    let grants = implicit_grants("box", &folders);
    assert!(grants.is_empty(), "Box excludes box");
}

#[test]
fn a_mixed_case_exclude_hides_secret_and_secret() {
    let folders = vec![folder("notes", JoinedAccess::Rw, &["Secret"])];
    for (machine, path) in [("secret", "x"), ("SECRET", "y")] {
        let grants = implicit_grants(machine, &folders);
        assert!(
            !access::allows(&grants, "notes", path, false),
            "exclude Secret hides {machine}/{path}"
        );
    }
    assert!(
        access::allows(&implicit_grants("other", &folders), "notes", "x", false),
        "a machine that is not excluded still sees the share"
    );
}

#[test]
fn an_unreadable_marker_source_grants_no_full_join() {
    let door = ShareDoor::default();
    door.set_config_reader(|| Err("config unreadable".to_owned()));
    let view = door.view();
    assert!(view.full.is_none());
    assert!(view.folders.is_empty());
    assert!(view.enabled, "a read error is not the off switch");
}

#[test]
fn inactive_credentials_refuse_mutations_but_deny_reads_as_unauthorized()
-> Result<(), Box<dyn std::error::Error>> {
    let dir = tempfile::tempdir()?;
    let registry = ReloadingWorkloadRegistry::load(dir.path().join("registry"))?;
    let principal = Principal::Share {
        id: "revoked".to_owned(),
    };
    let door = ShareDoor::default();
    door.set_snapshot(ShareView {
        enabled: true,
        folders: vec![folder("notes", JoinedAccess::Rw, &[])],
        full: Some(BTreeSet::new()),
    });
    for (op, expected) in [
        ("write", "commit refused"),
        ("edit", "commit refused"),
        ("read", "unauthorized"),
        ("grep", "unauthorized"),
    ] {
        let line = format!(r#"{{"op":"{op}","share":"notes","path":"a"}}"#);
        let reply = answer(line.as_bytes(), &registry, &principal, &door);
        let response: serde_json::Value = serde_json::from_str(&reply)?;
        assert_eq!(response["error"], expected, "{op}: {reply}");
    }
    let commits = *door.inner.commits.lock().map_err(|err| err.to_string())?;
    assert_eq!(commits, 0);
    Ok(())
}

#[test]
fn enabled_false_refuses_share_calls_and_lists_nothing() {
    let registry = crate::workload::ReloadingWorkloadRegistry::load(
        std::env::temp_dir().join(format!("phux-share-b2-missing-{}", std::process::id())),
    )
    .expect("a missing registry loads empty");
    let principal = Principal::Share {
        id: "cred".to_owned(),
    };
    let off = ShareDoor::default();
    off.set_snapshot(ShareView {
        enabled: false,
        folders: vec![folder("notes", JoinedAccess::Rw, &[])],
        full: Some(BTreeSet::new()),
    });
    let ping = answer(br#"{"op":"ping"}"#, &registry, &principal, &off);
    assert!(ping.contains("unavailable"), "{ping}");
    let listed = answer(br#"{"op":"ls"}"#, &registry, &principal, &off);
    assert!(listed.contains("unavailable"), "{listed}");
    assert!(
        !listed.contains("notes"),
        "a disabled share lists nothing: {listed}"
    );

    let on = ShareDoor::default();
    on.set_snapshot(ShareView {
        enabled: true,
        folders: vec![folder("notes", JoinedAccess::Rw, &[])],
        full: Some(BTreeSet::new()),
    });
    let open = answer(br#"{"op":"ping"}"#, &registry, &principal, &on);
    assert!(open.contains("unauthorized"), "{open}");
    assert!(!open.contains("unavailable"), "{open}");
}

#[test]
fn the_change_feed_follows_enabled_joined_and_exclude() {
    let entries = vec![
        folder("notes", JoinedAccess::None, &[]),
        folder("album", JoinedAccess::Rw, &["sandbox"]),
    ];
    let box_satellite = phux_config::SatelliteConfigEntry {
        name: "box".to_owned(),
        endpoint: "quic://box.example:8788".to_owned(),
        enabled: true,
        token_file: None,
        cert_fingerprint: None,
        client_cert: None,
        client_key: None,
        color: None,
        link: Some(phux_config::UplinkLink::Full),
    };
    let mut sandbox = box_satellite.clone();
    sandbox.name = "sandbox".to_owned();
    let satellites = vec![box_satellite, sandbox];
    let rows = vec![
        feed::ChangeRow {
            share: "notes".to_owned(),
            path: "a".to_owned(),
            actor_credential: "box".to_owned(),
        },
        feed::ChangeRow {
            share: "album".to_owned(),
            path: "a".to_owned(),
            actor_credential: "box".to_owned(),
        },
    ];
    let off = ShareView::from_config(
        &phux_config::ShareCfg {
            enabled: false,
            entries: entries.clone(),
            ..phux_config::ShareCfg::default()
        },
        &satellites,
    );
    assert!(
        feed::rows_for_full_join(&off, "box", rows.clone()).is_empty(),
        "enabled = false admits no feed rows"
    );
    let on = ShareView::from_config(
        &phux_config::ShareCfg {
            enabled: true,
            entries,
            ..phux_config::ShareCfg::default()
        },
        &satellites,
    );
    let kept = feed::rows_for_full_join(&on, "box", rows.clone());
    assert_eq!(kept.len(), 1, "{kept:?}");
    assert_eq!(kept[0].share, "album");
    assert!(
        feed::rows_for_full_join(&on, "sandbox", rows).is_empty(),
        "an excluded machine sees no album rows, and joined none hides notes"
    );
}
