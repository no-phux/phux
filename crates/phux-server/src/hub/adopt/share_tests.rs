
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
fn an_unreadable_marker_source_grants_no_full_join() {
    let door = ShareDoor::default();
    door.set_config_reader(|| Err("config unreadable".to_owned()));
    let view = door.view();
    assert!(view.full.is_none());
    assert!(view.folders.is_empty());
}
