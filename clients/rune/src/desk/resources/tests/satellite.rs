//! A hub lists its satellites' documents only in its inventory: the hub's
//! organization holds none of their records. Rune still finds, shows and
//! streams them, without attaching a hub session for them, and its sidebar
//! files them under their satellite session.

use super::*;
use rune::a11y::Action;

/// The hub's `GET_STATE`: its own terminal, then the satellite's rows,
/// which belong to no hub session (#2051).
fn hub_snapshot(producer: &ResourceId, surface: &ResourceId) -> SessionSnapshot {
    SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work").with_key(Some(session())),
        ])
        .with_hosts(vec![phux_protocol::wire::info::HostInventory::reachable(
            "box".into(),
            vec![
                // Members name every kind the session holds (#2158).
                phux_protocol::wire::info::HostSessionInfo::new(SessionId::new(2), "lab")
                    .with_members(vec![producer.clone(), surface.clone()]),
            ],
        )])
        .with_resources(vec![
            ResourceInfo::new(id(1), WindowId::new(1), 80, 24)
                .with_session(Some(SessionId::new(1))),
            ResourceInfo::new(producer.clone(), WindowId::new(0), 80, 24),
            ResourceInfo::new(surface.clone(), WindowId::new(0), 0, 0)
                .with_kind(ResourceKind::PixelSurface)
                .with_parent(Some(producer.clone()))
                .with_title(Some("display".to_owned()))
                .with_control(Some(phux_protocol::wire::frame::ControlClass::Display)),
        ])
}

/// A phone on a hub showing its own `@1`, with the satellite's `box/@69`
/// listed (phux-cf5ww.12).
fn phone_on_hub() -> (Arc<Client>, Runtime<Desk>, ResourceId) {
    let (client, mut rt) = fixture(
        &[record(1, ResourceKind::Terminal)],
        &doc(LayoutNode::Leaf(id(1))),
    );
    let remote = ResourceId::satellite("box", 69);
    let request = client
        .with_control(phux_client_runtime::control::ControlPlane::refresh_topology)
        .unwrap();
    outbound(&client);
    let snapshot = hub_snapshot(&remote, &ResourceId::satellite("box", 70));
    crate::wire_fixture::answer(&client, request, CommandValue::State(snapshot));
    step(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&id(1)));
    outbound(&client);
    (client, rt, remote)
}

/// The satellite pane is subscribed through the hub and, once it streams,
/// is what the phone shows.
fn streams_onto(client: &Client, rt: &mut Runtime<Desk>, remote: &ResourceId) {
    let attach = outbound(client)
        .into_iter()
        .find_map(|f| match f {
            FrameKind::Command {
                request_id,
                command: Command::AttachResource { terminal_id, .. },
            } if terminal_id == *remote => Some(request_id),
            _ => None,
        })
        .expect("the satellite pane is subscribed through the hub");
    client
        .feed(FrameKind::CommandResult {
            request_id: attach,
            result: CommandResult::Ok,
        })
        .unwrap();
    let profile = BootstrapStreamProfile::SynthesizedVtRaw;
    for frame in bootstrap_frames(remote, [69, 1], profile, [80, 24], b"satellite") {
        client.feed(frame).unwrap();
    }
    for _ in 0..3 {
        step(rt);
    }
    rt.update(Desk::pass_pick_hold);
    step(rt);
    assert_eq!(rt.state.shown_resource(), Some(remote));
}

/// Tapping a satellite's pane in Sessions shows it, not the hub's own.
#[test]
fn a_phone_tap_on_a_satellite_pane_shows_it() {
    let (client, mut rt, remote) = phone_on_hub();
    rt.update(|d, _| d.open_phone_sessions());
    step(&mut rt);
    let row = crate::ui::element_keys::phone_pane(&remote, false);
    assert!(rt.accessibility_action(&row, Action::Click, None));
    step(&mut rt);
    streams_onto(&client, &mut rt, &remote);
    assert!(rt.state.phone_page().is_none(), "Sessions went onto it");
}

/// A blocked satellite agent with no question to answer in the Inbox opens
/// its pane on a tap: a phone has no Return to open it with.
#[test]
fn a_phone_tap_on_a_waiting_satellite_pane_in_the_inbox_opens_it() {
    let (client, mut rt, remote) = phone_on_hub();
    rt.update(|d, _| {
        let blocked = br#"{"name":"claude","state":"blocked"}"#.to_vec();
        let event = phux_client_runtime::control::Event::AgentMetadata {
            terminal_id: remote.clone(),
            value: Some(blocked),
        };
        d.activities.apply(&event, &[]);
        d.toggle_inbox();
    });
    step(&mut rt);
    let item = format!("inbox-item-{remote}");
    assert!(rt.accessibility_action(&item, Action::Click, None));
    step(&mut rt);
    assert!(!rt.state.inbox.open, "the Inbox went onto its pane");
    streams_onto(&client, &mut rt, &remote);
}
