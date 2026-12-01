use phux_config::JoinedAccess;

use super::*;

fn folder(name: &str, joined: JoinedAccess, exclude: &[&str]) -> ShareConfigEntry {
    ShareConfigEntry {
        name: name.to_owned(),
        joined,
        exclude: exclude.iter().map(|name| (*name).to_owned()).collect(),
    }
}

#[test]
fn implicit_grant_follows_joined_and_exclude_and_ignores_a_missing_marker() {
    let folders = vec![
        folder("notes", JoinedAccess::Rw, &[]),
        folder("notes", JoinedAccess::Ro, &[]),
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
                share: "album".to_owned(),
                prefix: String::new(),
                write: false,
            },
        ]
    );
    assert!(
        implicit_grants("sandbox", &folders)
            .iter()
            .all(|grant| grant.share != "album"),
        "an excluded machine does not receive that folder"
    );
    let unmarked = ShareView::unreadable();
    assert!(unmarked.full.is_none());
    let marked = ShareView::from_config(&folders, &[]);
    assert_eq!(marked.full.as_ref().map(BTreeSet::len), Some(0));
}

#[test]
fn a_revocation_under_the_share_lock_refuses_the_commit() {
    let door = ShareDoor::default();
    door.set_snapshot(ShareView {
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
    let view = ShareView::from_config(&folders, &satellites);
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
    let principal = access::view_after_class(&class, || panic!("the view was read"));
    assert!(principal.is_none());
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
fn an_unreadable_marker_source_grants_no_full_join() {
    let door = ShareDoor::default();
    door.set_config_reader(|| Err("config unreadable".to_owned()));
    let view = door.view();
    assert!(view.full.is_none());
    assert!(view.folders.is_empty());
}
