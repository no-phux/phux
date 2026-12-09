//! A machine heading's dot says how the way to that machine stands: a
//! ring while it comes back past the banner's delay, the failed tone once
//! it is down, nothing while it is up; and its name says so too.

use std::time::Duration;

use phux_client_runtime::control::{SatelliteSession, Status};
use phux_protocol::ids::{ResourceId, SatelliteHost};
use rune::Runtime;

use crate::desk::Desk;

/// A window attached to a hub that relays `box`'s session live.
fn relaying() -> Runtime<Desk> {
    let mut rt = super::super::tests::listed(true);
    let hub = crate::test_support::terminal::Replica::new(120, 40, 1);
    rt.update(move |d, _| {
        d.connection.client = Some(hub.client);
        d.connection.status = Status::Attached;
        let topology = d.connection.topology.as_mut().expect("a topology");
        let mut pane = topology.panes[0].clone();
        let remote = ResourceId::satellite("box", 7);
        pane.terminal_id = remote.clone();
        pane.session_id = 0;
        pane.session_name = "box".to_owned();
        topology.panes.push(pane);
        let mut record = topology.resources[0].clone();
        record.id = remote.clone();
        record.session_id = 0;
        topology.resources.push(record);
        topology.satellite_sessions.push(SatelliteSession {
            host: "box".to_owned(),
            name: "work".to_owned(),
            members: vec![remote],
        });
        topology
            .reachable_satellites
            .push(SatelliteHost::new("box"));
    });
    rt.frame(1.0);
    rt
}

/// The `box` heading's name, and the ring its dot wears, if any.
fn heading(rt: &mut Runtime<Desk>) -> (String, Option<String>) {
    rt.frame(2.0);
    let key = crate::ui::element_keys::host("box");
    let label = crate::ui::element(rt, &key).label.unwrap_or_default();
    let ring = (rt.elements().into_iter())
        .filter(|e| !e.exiting)
        .filter_map(|e| e.key)
        .find(|k| k.starts_with("host-ring-box-"));
    (label, ring)
}

#[test]
fn a_machine_heading_shows_how_its_link_stands() {
    let mut rt = relaying();
    assert_eq!(rt.state.link_state(), phux_design::State::Done);
    assert_eq!(
        heading(&mut rt),
        ("box".to_owned(), None),
        "up: just the dot"
    );

    // A resync is over before anyone should notice: no ring yet.
    rt.update(|d, _| {
        d.connection.status = Status::Connecting;
        d.link.down_for(Duration::from_millis(300));
    });
    assert_eq!(heading(&mut rt).1, None, "not inside the banner's delay");

    rt.update(|d, _| d.link.down_for(Duration::from_secs(2)));
    let (label, ring) = heading(&mut rt);
    assert_eq!(label, "box, reconnecting");
    assert_eq!(ring.as_deref(), Some("host-ring-box-reconnecting"));

    rt.update(|d, _| d.connection.status = Status::Failed);
    let (label, ring) = heading(&mut rt);
    assert_eq!(label, "box, offline");
    assert_eq!(ring.as_deref(), Some("host-ring-box-offline"));

    rt.update(|d, _| d.connection.status = Status::Attached);
    assert_eq!(heading(&mut rt).1, None, "back up, the ring goes");
}

#[test]
fn a_machine_the_hub_lost_shows_offline_while_the_hub_is_up() {
    let mut rt = relaying();
    // The hub drops `box`: its inventory row turns unreachable and lists
    // no sessions, but its panes are still listed, so its heading stays.
    rt.update(|d, _| {
        let topology = d.connection.topology.as_mut().expect("a topology");
        topology.satellite_sessions.clear();
        topology.reachable_satellites.clear();
        topology
            .unreachable_satellites
            .push(SatelliteHost::new("box"));
    });
    assert_eq!(rt.state.link_state(), phux_design::State::Done);
    let (label, ring) = heading(&mut rt);
    assert_eq!(label, "box, offline");
    assert_eq!(ring.as_deref(), Some("host-ring-box-offline"));

    rt.update(|d, _| {
        let topology = d.connection.topology.as_mut().expect("a topology");
        topology.unreachable_satellites.clear();
        topology
            .reachable_satellites
            .push(SatelliteHost::new("box"));
    });
    assert_eq!(heading(&mut rt), ("box".to_owned(), None), "back: no ring");
}
