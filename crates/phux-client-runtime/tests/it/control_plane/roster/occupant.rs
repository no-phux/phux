//! The `phux.pane-occupant/v1` foreground names the pane (#2377) and
//! survives a refresh the snapshot cannot carry it through.
use super::*;
use phux_protocol::wire::frame::RESOURCE_PANE_OCCUPANT_KEY;

fn occupant_changed(plane: &mut ControlPlane, foreground: &str) {
    let record = format!(r#"{{"foreground":"{foreground}","is_pane_shell":false}}"#);
    metadata_changed(plane, RESOURCE_PANE_OCCUPANT_KEY, Some(record.as_bytes()));
}

#[test]
fn the_foreground_names_the_pane_and_follows_it() {
    let mut plane = settled();
    let label = |plane: &ControlPlane| plane.topology().unwrap().pane(&terminal()).unwrap().label();
    occupant_changed(&mut plane, "claude");
    assert!(label(&plane).starts_with("claude"), "{}", label(&plane));
    assert!(
        plane
            .take_events()
            .iter()
            .any(|event| matches!(event, Event::BackgroundWork { .. })),
        "the event bindings re-read the label on"
    );
    occupant_changed(&mut plane, "npm");
    let _ = refresh_after_settling(&mut plane, snapshot());
    assert!(
        label(&plane).starts_with("npm"),
        "a refresh keeps it: {}",
        label(&plane)
    );
}

/// The record's `password` marks a pane whose tty reads a password, keeps
/// it through a refresh, and a record without it (an older server's, or
/// the prompt's end) clears it.
#[test]
fn a_password_prompt_marks_the_pane_and_survives_a_refresh() {
    let mut plane = settled();
    let password = |plane: &ControlPlane| {
        plane
            .topology()
            .unwrap()
            .pane(&terminal())
            .unwrap()
            .password
    };
    assert!(!password(&plane));
    let record = br#"{"foreground":"sudo","is_pane_shell":false,"password":true}"#;
    metadata_changed(&mut plane, RESOURCE_PANE_OCCUPANT_KEY, Some(record));
    assert!(password(&plane));
    assert!(
        (plane.take_events().iter()).any(|event| matches!(event, Event::BackgroundWork { .. })),
        "windows re-read the topology on it"
    );
    let _ = refresh_after_settling(&mut plane, snapshot());
    assert!(password(&plane), "a refresh keeps it");
    occupant_changed(&mut plane, "sudo");
    assert!(!password(&plane), "the prompt ended");
}

/// `phux.parent/v1` names the pane a pane was started from, and a refresh
/// keeps it as it keeps the foreground.
#[test]
fn the_parent_folds_the_pane_and_survives_a_refresh() {
    use phux_protocol::wire::frame::RESOURCE_PARENT_KEY;
    let mut plane = settled();
    let parent = |plane: &ControlPlane| {
        plane
            .topology()
            .unwrap()
            .pane(&terminal())
            .unwrap()
            .parent
            .clone()
    };
    metadata_changed(&mut plane, RESOURCE_PARENT_KEY, Some(b"7"));
    assert_eq!(parent(&plane), Some(ResourceId::local(7)));
    assert!(
        (plane.take_events().iter()).any(|event| matches!(event, Event::TopologyChanged)),
        "lists re-read the topology"
    );
    let _ = refresh_after_settling(&mut plane, snapshot());
    assert_eq!(
        parent(&plane),
        Some(ResourceId::local(7)),
        "a refresh keeps it"
    );
    metadata_changed(&mut plane, RESOURCE_PARENT_KEY, None);
    assert_eq!(parent(&plane), None, "a delete makes it a root");
}

/// `phux.unseen/v1` marks the pane, and a refresh keeps the mark.
#[test]
fn the_unseen_mark_survives_a_refresh() {
    use phux_protocol::wire::frame::{PaneUnseen, RESOURCE_UNSEEN_KEY};
    let mut plane = settled();
    let unseen = |plane: &ControlPlane| plane.topology().unwrap().pane(&terminal()).unwrap().unseen;
    assert_eq!(unseen(&plane), None);
    metadata_changed(&mut plane, RESOURCE_UNSEEN_KEY, Some(b"bell"));
    assert!(
        (plane.take_events().iter()).any(|event| matches!(event, Event::TopologyChanged)),
        "lists re-read the topology"
    );
    let _ = refresh_after_settling(&mut plane, snapshot());
    assert_eq!(unseen(&plane), Some(PaneUnseen::Bell));
    metadata_changed(&mut plane, RESOURCE_UNSEEN_KEY, Some(b"seen"));
    assert_eq!(unseen(&plane), Some(PaneUnseen::Seen));
}

/// `phux.recap/v1` says what the pane's agent's last turn did, survives a
/// refresh, and clears when deleted.
#[test]
fn the_recap_follows_the_record_and_survives_a_refresh() {
    use phux_protocol::wire::frame::RESOURCE_RECAP_KEY;
    let mut plane = settled();
    let recap = |plane: &ControlPlane| {
        (plane.topology())
            .and_then(|topology| topology.pane(&terminal())?.recap.clone())
            .map(|r| (r.message, r.diff.and_then(|d| d.words())))
    };
    assert_eq!(recap(&plane), None);
    let record = br#"{"message":"Fixed it.","diff":{"files":1,"added":1,"deleted":1}}"#;
    metadata_changed(&mut plane, RESOURCE_RECAP_KEY, Some(record));
    assert!(
        (plane.take_events().iter()).any(|event| matches!(event, Event::TopologyChanged)),
        "lists re-read the topology"
    );
    let _ = refresh_after_settling(&mut plane, snapshot());
    let expected = (
        "Fixed it.".to_owned(),
        Some("1 file changed +1 \u{2212}1".to_owned()),
    );
    assert_eq!(recap(&plane), Some(expected), "a refresh keeps it");
    metadata_changed(&mut plane, RESOURCE_RECAP_KEY, None);
    assert_eq!(recap(&plane), None, "a delete clears it");
}

/// `phux.sized-by/v1` names the client whose view sized the pane, survives a
/// topology refresh, and clears when deleted.
#[test]
fn sized_by_follows_the_record_and_survives_a_refresh() {
    use phux_protocol::wire::frame::RESOURCE_SIZED_BY_KEY;
    let mut plane = settled();
    let sized_by = |plane: &ControlPlane| {
        plane
            .topology()
            .unwrap()
            .pane(&terminal())
            .unwrap()
            .sized_by
            .clone()
    };
    assert_eq!(sized_by(&plane), None);
    let phone = br#"{"client":7,"client_name":"phux-rune/0.1.95","platform":"ios"}"#;
    metadata_changed(&mut plane, RESOURCE_SIZED_BY_KEY, Some(phone));
    assert_eq!(
        sized_by(&plane)
            .as_ref()
            .map(phux_client_runtime::control::SizedBy::summary),
        Some("Sized by phux-rune's phone".to_owned())
    );
    assert!(
        plane
            .take_events()
            .iter()
            .any(|event| matches!(event, Event::TopologyChanged)),
        "views re-read the topology"
    );
    let _ = refresh_after_settling(&mut plane, snapshot());
    assert_eq!(
        sized_by(&plane).as_ref().map(|s| s.client),
        Some(7),
        "a refresh keeps it"
    );
    metadata_changed(&mut plane, RESOURCE_SIZED_BY_KEY, None);
    assert_eq!(sized_by(&plane), None, "a delete clears it");
}

/// `phux.ports/v1` is the pane's listening ports, once a consumer follows
/// them: kept on its descriptor through a refresh, announced, and readable
/// through the accessor.
#[test]
fn the_listening_ports_follow_the_record_and_survive_a_refresh() {
    use phux_protocol::wire::frame::RESOURCE_PORTS_KEY;
    let mut plane = settled();
    assert!(
        !refresh_after_settling(&mut plane, with_second_pane())
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::SubscribeMetadata { key, .. } if key == RESOURCE_PORTS_KEY
            )),
        "nobody asked: a new pane's ports cost no subscription"
    );
    plane.follow_ports(&terminal());
    let frames = outbound(&mut plane);
    assert!(
        matches!(
            frames.as_slice(),
            [
                FrameKind::SubscribeMetadata { key: subscribed, .. },
                FrameKind::GetMetadata { key: read, .. },
            ] if subscribed == RESOURCE_PORTS_KEY && read == RESOURCE_PORTS_KEY
        ),
        "following an inventoried pane subscribes and reads it now: {frames:?}"
    );
    plane.follow_ports(&terminal());
    assert!(outbound(&mut plane).is_empty(), "following twice is once");
    assert_eq!(plane.listening_ports(&terminal()), None, "not read yet");
    let record = br#"{"ports":[{"port":5173,"address":"127.0.0.1","family":"ipv4","pid":9}]}"#;
    metadata_changed(&mut plane, RESOURCE_PORTS_KEY, Some(record));
    let port = |plane: &ControlPlane| {
        plane
            .listening_ports(&terminal())
            .map(|ports| ports.iter().map(|entry| entry.port).collect::<Vec<_>>())
    };
    assert_eq!(port(&plane), Some(vec![5173]));
    assert!(
        plane.take_events().iter().any(|event| matches!(
            event,
            Event::PortsChanged { ports: Some(ports), .. } if ports[0].is_loopback()
        )),
        "the change is announced"
    );
    let _ = refresh_after_settling(&mut plane, snapshot());
    assert_eq!(port(&plane), Some(vec![5173]), "a refresh keeps it");
    metadata_changed(&mut plane, RESOURCE_PORTS_KEY, Some(br#"{"ports":[]}"#));
    assert_eq!(port(&plane), Some(Vec::new()), "listening on nothing");
}

/// A followed pane that leaves the inventory without a close (a server
/// restart) is forgotten: the id coming back names another pane.
#[test]
fn a_followed_pane_that_leaves_the_inventory_is_forgotten() {
    use phux_protocol::wire::frame::RESOURCE_PORTS_KEY;
    let mut plane = settled();
    plane.follow_ports(&terminal());
    let _ = outbound(&mut plane);
    let mut emptied = snapshot();
    emptied.resources.clear();
    let _ = refresh_after_settling(&mut plane, emptied);
    let frames = refresh_after_settling(&mut plane, snapshot());
    assert!(
        !frames.iter().any(|frame| matches!(
            frame,
            FrameKind::SubscribeMetadata { key, .. } if key == RESOURCE_PORTS_KEY
        )),
        "{frames:?}"
    );
}

/// Unfollowing forgets the ports and hears no later change of them.
#[test]
fn an_unfollowed_panes_ports_are_forgotten_and_no_longer_announced() {
    use phux_protocol::wire::frame::RESOURCE_PORTS_KEY;
    let mut plane = settled();
    plane.follow_ports(&terminal());
    let _ = outbound(&mut plane);
    let record = br#"{"ports":[{"port":5173,"address":"127.0.0.1","family":"ipv4","pid":9}]}"#;
    metadata_changed(&mut plane, RESOURCE_PORTS_KEY, Some(record));
    assert!(plane.listening_ports(&terminal()).is_some());
    let _ = plane.take_events();
    plane.unfollow_ports(&terminal());
    assert_eq!(plane.listening_ports(&terminal()), None);
    metadata_changed(&mut plane, RESOURCE_PORTS_KEY, Some(record));
    assert_eq!(plane.listening_ports(&terminal()), None);
    assert!(
        !plane
            .take_events()
            .iter()
            .any(|event| matches!(event, Event::PortsChanged { .. })),
        "no longer announced"
    );
    plane.unfollow_ports(&terminal());
}
