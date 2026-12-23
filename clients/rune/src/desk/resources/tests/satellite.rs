//! A hub lists its satellites' documents only in its inventory: the hub's
//! organization holds none of their records. Rune still finds, shows and
//! streams them, without attaching a hub session for them, and its sidebar
//! files them under their satellite session.

use super::*;
use rune::a11y::Action;

fn satellite_frames(id: &ResourceId, bytes: &[u8]) -> [FrameKind; 3] {
    let profile = BootstrapStreamProfile::PixelSurfacePngV1;
    bootstrap_frames(id, [70, 1], profile, [0, 0], bytes)
}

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

/// The satellite's surface is a document in the palette, with its host.
fn assert_in_palette(rt: &Runtime<Desk>, surface: &ResourceId) {
    let hit = rt
        .state
        .palette_hits()
        .into_iter()
        .find(|h| matches!(&h.item.target, crate::palette::Target::Terminal { id, .. } if id == surface))
        .expect("the satellite's surface is in the palette");
    assert_eq!(hit.item.kind, "document");
    assert_eq!(hit.item.title, "display");
    assert!(hit.item.detail.starts_with("box · "), "{}", hit.item.detail);
    // Its producer declared a control class through the hub's listing.
    assert!(
        hit.item.detail.ends_with("Live mirror"),
        "{}",
        hit.item.detail
    );
}

/// The sidebar files the terminal and the mirror under their satellite session.
fn assert_in_sidebar(rt: &mut Runtime<Desk>) {
    rt.frame(1.0);
    let texts: Vec<_> = rt.elements().into_iter().filter_map(|el| el.text).collect();
    assert!(texts.iter().any(|t| t == "box · lab"), "{texts:?}");
    assert!(
        rt.find(&crate::ui::element_keys::sidebar_row(
            &ResourceId::satellite("box", 69)
        ))
        .is_some(),
        "its terminal"
    );
    assert!(
        rt.find(&crate::ui::element_keys::sidebar_row(
            &ResourceId::satellite("box", 70)
        ))
        .is_some(),
        "its mirror"
    );
    assert!(
        !texts.iter().any(|t| t == "box/@70"),
        "a document member is not also drawn as a terminal row: {texts:?}"
    );
}

/// Clicking the mirror subscribes it through the hub, with no hub session,
/// and its frames stream in.
fn click_and_stream(client: &Client, rt: &mut Runtime<Desk>, surface: &ResourceId) {
    assert!(rt.accessibility_action(
        &crate::ui::element_keys::sidebar_row(&ResourceId::satellite("box", 70)),
        Action::Click,
        None
    ));
    step(rt);
    let sent = outbound(client);
    assert!(
        !sent.iter().any(|f| matches!(f, FrameKind::Attach { .. })),
        "no hub session is attached for a satellite's resource: {sent:?}"
    );
    let subscribe = sent
        .iter()
        .find_map(|f| match f {
            FrameKind::Command {
                request_id,
                command: Command::AttachResource { terminal_id, .. },
            } if *terminal_id == *surface => Some(*request_id),
            _ => None,
        })
        .expect("the surface is subscribed through the hub");
    client
        .feed(FrameKind::CommandResult {
            request_id: subscribe,
            result: CommandResult::Ok,
        })
        .unwrap();
    for frame in satellite_frames(surface, PNG) {
        client.feed(frame).unwrap();
    }
    step(rt);
    assert_eq!(
        rt.state.connection.shown.as_ref().unwrap().resource,
        *surface
    );
    let Body::Surface(image) = &rt.state.connection.resources.entries[surface].body else {
        panic!("the satellite's image reached the mirror");
    };
    assert_eq!(image.wait(), Ok([4, 2]));
    step(rt);
    assert_eq!(rt.state.document_input_frame(surface), Some([4, 2]));
    rt.frame(1.0);
    let texts: Vec<_> = rt.elements().into_iter().filter_map(|el| el.text).collect();
    assert!(
        texts.iter().any(|t| t.contains("Live mirror"))
            && !texts.iter().any(|t| t.contains("Read-only")),
        "{texts:?}"
    );
}

#[test]
fn a_satellite_surface_on_a_hub_is_listed_shown_and_streamed() {
    let (client, mut rt) = fixture(
        &[record(1, ResourceKind::Terminal)],
        &doc(LayoutNode::Leaf(id(1))),
    );
    let producer = ResourceId::satellite("box", 69);
    let surface = ResourceId::satellite("box", 70);
    let request = client
        .with_control(phux_client_runtime::control::ControlPlane::refresh_topology)
        .unwrap();
    outbound(&client);
    let snapshot = hub_snapshot(&producer, &surface);
    crate::wire_fixture::answer(&client, request, CommandValue::State(snapshot));
    step(&mut rt);
    assert!(rt.state.is_document(&surface), "the surface is a document");
    assert_in_palette(&rt, &surface);
    outbound(&client);
    assert_in_sidebar(&mut rt);
    click_and_stream(&client, &mut rt, &surface);
}

fn split_inventory() -> SessionSnapshot {
    use phux_protocol::wire::info::HostInventory;

    SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "work").with_key(Some(session())),
        ])
        .with_resources(vec![
            ResourceInfo::new(id(1), WindowId::new(1), 80, 24)
                .with_session(Some(SessionId::new(1)))
                .with_cwd(Some("/hub/work".into())),
        ])
        .with_hosts(vec![
            HostInventory::reachable("box".into(), Vec::new()),
            HostInventory::unreachable("down".into(), "offline"),
        ])
}

#[test]
fn a_host_picker_split_routes_the_new_shell_and_keeps_both_panes() {
    use crate::keys::Shortcut;
    use crate::palette::Target;
    use phux_protocol::wire::frame::SpawnResult;

    let (client, mut rt) = fixture(
        &[record(1, ResourceKind::Terminal)],
        &doc(LayoutNode::Leaf(id(1))),
    );
    let remote = ResourceId::satellite("box", 1);
    outbound(&client);
    rt.update(|desk, tx| desk.shortcut(Shortcut::SplitOnHost, tx));
    let state_request = client.with_control(ControlPlane::refresh_topology).unwrap();
    answer(
        &client,
        state_request,
        CommandValue::State(split_inventory()),
    );
    step(&mut rt);
    let hits = rt.state.palette_hits();
    assert_eq!(hits.len(), 2, "only the reachable host is a choice");
    let target = Target::SplitHost(Some("box".into()), SplitDir::Horizontal);
    assert!(hits.iter().any(|hit| hit.item.target == target));
    outbound(&client);
    rt.update(|desk, tx| desk.palette_run_target(target, tx));
    let request_id = outbound(&client)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::SpawnResource {
                request_id,
                satellite: Some(host),
                cwd: None,
                owner_terminal: None,
                ..
            } if host.as_str() == "box" => Some(request_id),
            _ => None,
        })
        .expect("spawn on the selected host without the hub's working directory");
    client
        .feed(FrameKind::ResourceSpawned {
            request_id,
            result: SpawnResult::Ok(remote.clone()),
        })
        .unwrap();
    step(&mut rt);
    let attach = outbound(&client)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::AttachResource { terminal_id, .. },
            } if terminal_id == remote => Some(request_id),
            _ => None,
        })
        .expect("subscribe to the remote shell through the hub");
    client
        .feed(FrameKind::CommandResult {
            request_id: attach,
            result: CommandResult::Ok,
        })
        .unwrap();
    stream_split(&client, &remote);
    // One poll writes the arrangement and requests focus; the next opens it.
    step(&mut rt);
    step(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&remote));
    let tree = rt.state.connection.layout.as_ref().expect("mixed layout");
    assert!(matches!(
        tree,
        LayoutNode::Split {
            dir: SplitDir::Horizontal,
            ..
        }
    ));
    assert_eq!(leaves(tree), [id(1), remote.clone()]);
    assert!(rt.state.view_of(&id(1)).is_some());
    assert!(rt.state.view_of(&remote).is_some());
    let sent = outbound(&client);
    assert!(sent.iter().any(|frame| matches!(frame,
        FrameKind::Command { command: Command::ArrangementReplace { arrangement: key, .. }, .. }
        if *key == arrangement()
    )));
    assert!(
        !sent
            .iter()
            .any(|frame| matches!(frame, FrameKind::Attach { .. }))
    );
    assert!(rt.find(&format!("pane-host-{remote}")).is_some());

    rt.update(|desk, _| assert!(desk.request_terminal_close(vec![remote.clone()])));
    assert!(outbound(&client).iter().any(|frame| matches!(frame,
        FrameKind::Command { command: Command::KillResource { terminal_id, .. }, .. }
        if terminal_id == &remote
    )));
}

fn stream_split(client: &Client, remote: &ResourceId) {
    for frame in bootstrap_frames(
        remote,
        [70, 1],
        BootstrapStreamProfile::SynthesizedVtRaw,
        [80, 24],
        b"remote shell",
    ) {
        client.feed(frame).unwrap();
    }
    let state_request = client.with_control(ControlPlane::refresh_topology).unwrap();
    let mut inventory = split_inventory();
    inventory
        .resources
        .push(ResourceInfo::new(remote.clone(), WindowId::new(0), 80, 24));
    answer(client, state_request, CommandValue::State(inventory));
}

/// A phone on a hub showing its own `@1`, with the satellite's `box/@69`
/// listed (phux-cf5ww.12).
fn phone_on_hub() -> (Arc<Client>, Runtime<Desk>, ResourceId) {
    let (client, mut rt) = fixture_on(
        &[record(1, ResourceKind::Terminal)],
        &doc(LayoutNode::Leaf(id(1))),
        true,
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
