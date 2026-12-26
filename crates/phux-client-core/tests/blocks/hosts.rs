//! Every session of a host.

use phux_client_core::blocks::{
    ClientLine, ClientRef, Followed as _, Heard, HostChange, HostLine, HostRead, HostUpdate,
    HostView, Link, Mirror, SessionLine,
};
use phux_core::{InstanceId, SessionKey, Stamp};
use proptest::prelude::*;
use serde_json::json;

use crate::host::{HOST, Host, INTAKE};

/// Before this host in any order of keys.
const FAR: phux_core::block::HostKey = phux_core::block::HostKey::from_bytes([3; 16]);

const SERVER: InstanceId = InstanceId::from_bytes([1; 16]);

fn line(host: phux_core::block::HostKey, n: u8, needs_you: u32) -> SessionLine {
    let mut model = Host::new();
    let key = model.session("work");
    let mut session = model.model.session(key).unwrap().clone();
    session.key = SessionKey::from_bytes([n; 16]);
    session.name = format!("s{n}");
    // The higher the number, the older.
    session.created = Stamp(u64::from(100 - n));
    SessionLine {
        host,
        session,
        blocks: 3,
        needs_you,
        unseen: needs_you / 2,
        shown_at: None,
    }
}

fn studio(link: Link) -> HostLine {
    HostLine {
        host: FAR,
        name: "studio".to_owned(),
        link: link.into(),
        note: None,
    }
}

fn phone(id: u32) -> ClientLine {
    ClientLine {
        client: ClientRef {
            id,
            name: "phone".to_owned(),
        },
        platform: None,
        session: None,
        tab: None,
        block: None,
        zoomed: None,
    }
}

fn read(live: u64, sessions: Vec<SessionLine>) -> HostRead {
    HostRead {
        host: HOST,
        server: SERVER,
        name: "desk".to_owned(),
        intake: INTAKE,
        live,
        sessions,
        hosts: vec![studio(Link::Up)],
        clients: vec![phone(4)],
    }
}

const fn update(live: u64, changes: Vec<HostChange>) -> HostUpdate {
    let server = SERVER;
    HostUpdate {
        server,
        live,
        changes,
    }
}

fn changed(line: SessionLine) -> HostChange {
    HostChange::Session(Box::new(line))
}

#[test]
fn a_sidebar_follows_every_session_and_its_counts() {
    let mut mirror: Mirror<HostView> = Mirror::new();
    let lines = vec![line(FAR, 9, 1), line(HOST, 1, 0), line(HOST, 2, 2)];
    assert_eq!(mirror.read(read(5, lines)), Heard::Changed);
    let names = |mirror: &Mirror<HostView>| -> Vec<_> {
        let view = mirror.view().unwrap();
        let lines = view.sessions().into_iter();
        lines
            .map(|line| (line.session.name.clone(), line.needs_you))
            .collect()
    };
    let of = |all: &[(&str, u32)]| -> Vec<_> {
        all.iter()
            .map(|(name, n)| ((*name).to_owned(), *n))
            .collect()
    };
    // Its own first, the oldest first.
    assert_eq!(names(&mirror), of(&[("s2", 2), ("s1", 0), ("s9", 1)]));
    assert_eq!(mirror.view().unwrap().needs_you(), 3);
    assert_eq!(mirror.view().unwrap().unseen(), 1);
    assert_eq!(
        mirror.update(update(6, vec![changed(line(HOST, 1, 4))])),
        Heard::Changed
    );
    let gone = HostChange::SessionGone(HOST, SessionKey::from_bytes([2; 16]));
    assert_eq!(mirror.update(update(7, vec![gone])), Heard::Changed);
    assert_eq!(names(&mirror), of(&[("s1", 4), ("s9", 1)]));
    // Something not kept here, then a link and a client.
    assert_eq!(mirror.update(update(8, vec![])), Heard::Changed);
    let more = vec![
        HostChange::Host(studio(Link::Unreachable)),
        HostChange::Client(phone(5)),
    ];
    assert_eq!(mirror.update(update(9, more)), Heard::Changed);
    let less = vec![HostChange::ClientGone(4)];
    assert_eq!(mirror.update(update(10, less)), Heard::Changed);
    let view = mirror.view().unwrap();
    assert_eq!(view.hosts().next().unwrap().link, Link::Unreachable.into());
    assert_eq!(
        view.clients()
            .map(|line| line.client.id)
            .collect::<Vec<_>>(),
        [5]
    );
    assert_eq!(
        (view.host(), view.name(), view.intake()),
        (HOST, "desk", INTAKE)
    );
    let here = view.session(HOST, SessionKey::from_bytes([1; 16])).unwrap();
    assert_eq!(here.needs_you, 4);
    assert_eq!(
        mirror.update(update(11, vec![HostChange::HostGone(FAR)])),
        Heard::Changed
    );
    assert_eq!(mirror.view().unwrap().hosts().count(), 0);
}

#[test]
fn a_gap_in_the_lists_asks_for_them_again() {
    let mut mirror: Mirror<HostView> = Mirror::new();
    let _ = mirror.read(read(5, vec![line(HOST, 1, 0)]));
    let before = mirror.view().unwrap().clone();
    assert_eq!(
        mirror.update(update(5, vec![changed(line(HOST, 1, 9))])),
        Heard::Same
    );
    assert_eq!(
        mirror.update(update(7, vec![changed(line(HOST, 1, 9))])),
        Heard::ReadAgain
    );
    assert_eq!(*mirror.view().unwrap(), before);
    assert_eq!(mirror.read(read(4, vec![])), Heard::ReadAgain);
    assert_eq!(mirror.read(read(7, vec![])), Heard::Changed);
    assert_eq!(
        mirror.update(update(8, vec![HostChange::Unknown])),
        Heard::ReadAgain
    );
    let mut other = update(8, vec![]);
    other.server = InstanceId::from_bytes([2; 16]);
    let _ = mirror.read(read(7, vec![]));
    assert_eq!(mirror.update(other), Heard::ReadAgain);
}

#[test]
fn the_lines_read_from_what_a_server_sends() {
    let link: HostLine = serde_json::from_value(json!({
        "host": FAR, "name": "studio", "link": "asleep", "note": "back at nine",
    }))
    .unwrap();
    assert!(link.link.known().is_none());
    let text = serde_json::to_value(line(HOST, 1, 2)).unwrap();
    let back: SessionLine = serde_json::from_value(text).unwrap();
    assert_eq!(back, line(HOST, 1, 2));
}

proptest! {
    #[test]
    fn lists_plus_changes_equal_fresh_lists(
        steps in prop::collection::vec((any::<bool>(), 1..6_u8, any::<bool>(), 0..4_u32), 1..40),
    ) {
        let mut truth = std::collections::BTreeMap::new();
        let mut view = HostView::from_read(read(0, vec![]));
        for (live, (far, n, goes, needs_you)) in (1..).zip(steps) {
            let host = if far { FAR } else { HOST };
            let key = SessionKey::from_bytes([n; 16]);
            let change = if goes {
                truth.remove(&(host, key));
                HostChange::SessionGone(host, key)
            } else {
                truth.insert((host, key), line(host, n, needs_you));
                changed(line(host, n, needs_you))
            };
            let _ = view.take(update(live, vec![change]), &mut ());
            let fresh = HostView::from_read(read(live, truth.values().cloned().collect()));
            prop_assert_eq!(&view, &fresh);
        }
    }
}
