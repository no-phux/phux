//! Tab closes, held closes and server closes retire projected native views.
use super::*;
use phux_client_runtime::control::Event;
use phux_protocol::wire::frame::{CloseReason, Command, FrameKind};

fn ended(n: u32) -> Event {
    Event::TerminalClosed {
        terminal_id: id(n),
        exit_status: Some(0),
        signal: None,
        reason: CloseReason::Unknown,
    }
}

fn no_terminations(frames: &[FrameKind]) {
    assert!(
        !frames.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::ResourceTerminate { .. } | Command::KillResource { .. },
                ..
            }
        )),
        "no terminal may be terminated: {frames:?}"
    );
}

fn assert_native_views_retired(rt: &Runtime<Desk>, closed: &[u32]) {
    assert!(rt.state.connection.tabs.presentations.is_empty());
    for n in closed {
        assert!(
            !rt.state.connection.others.contains_key(&id(*n)),
            "{n} lingers in others"
        );
        assert!(
            !rt.state.connection.tabs.recent.contains(&id(*n)),
            "{n} lingers in recent"
        );
    }
}

/// A desktop window on a server that keeps closes for Undo Close.
fn held_native_window() -> Runtime<Desk> {
    use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt2, ServerFeatureExt2Set};
    let caps = crate::test_support::terminal::organized(
        ServerCapabilities::new()
            .with_features_ext2(ServerFeatureExt2Set::with(&[ServerFeatureExt2::UndoClose])),
    );
    let replica = crate::test_support::terminal::Replica::with_capabilities(120, 40, 3, caps);
    let doc = ArrangementDoc::from_groups(vec![
        group(1, "1", split(1, 2)),
        group(2, "2", LayoutNode::Leaf(id(3))),
    ]);
    crate::test_support::arranged::arrange(&replica.client, 3, &doc);
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    desk.connection.status = phux_client_runtime::control::Status::Attached;
    let session = crate::test_support::server::session(1, "phux", 1);
    let panes = (1..=3)
        .map(|n| crate::test_support::server::pane(n, &session, format!("Pane {n}"), None))
        .collect();
    let mut topology = crate::desk::topology(vec![session], panes);
    crate::test_support::server::terminal_resources(&mut topology);
    desk.connection.topology = Some(topology);
    desk.settings.tab_bar = phux_config_core::rune::TabBar::Top;
    add_agents(&mut desk);
    let env = rune::Env::new(true, crate::test_support::SCALE);
    let mut rt = crate::test_support::live::live(desk, (1100.0, 720.0), env);
    rt.update(|d, _| {
        d.connection.view_server = Some(vec![1; 16]);
        d.relayout();
    });
    settle_springs(&mut rt);
    rt
}

#[test]
fn hiding_a_closed_tab_retires_its_projected_native_views() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(3), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().unwrap()),
        [id(41), id(42)]
    );
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, _| assert!(d.retire_terminals(vec![id(1), id(2)])));

    assert!(
        shown(&rt).is_none(),
        "the closed native view stays off screen"
    );
    assert_eq!(
        rt.state
            .connection
            .wanted
            .as_ref()
            .map(|(wanted, _)| wanted),
        Some(&id(3)),
        "the next tab is chosen, not the closed projected view"
    );
    assert!(rt.state.connection.layout.is_none());
    assert!(rt.state.recently_closed(&id(1)) && rt.state.recently_closed(&id(2)));
    assert_native_views_retired(&rt, &[1, 2, 41, 42]);
    let frames = crate::wire_fixture::outbound(&client);
    no_terminations(&frames);
}

#[test]
fn holding_a_closed_tab_retires_its_projected_native_views() {
    let mut rt = held_native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(3), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().unwrap()),
        [id(41), id(42)]
    );
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, _| assert!(d.hold_closes(&[vec![id(1), id(2)]])));

    assert!(rt.state.recently_closed(&id(1)) && rt.state.recently_closed(&id(2)));
    assert!(
        shown(&rt).is_none(),
        "the held native view stays off screen"
    );
    assert_eq!(
        rt.state
            .connection
            .wanted
            .as_ref()
            .map(|(wanted, _)| wanted),
        Some(&id(3)),
        "the next tab is chosen, not the held projected view"
    );
    assert!(rt.state.connection.layout.is_none());
    assert_native_views_retired(&rt, &[1, 2, 41, 42]);
    let frames = crate::wire_fixture::outbound(&client);
    assert!(
        frames.iter().any(|frame| matches!(
            frame,
            FrameKind::Command {
                command: Command::HoldClose {
                    ids,
                    grace_ms,
                    end_session,
                },
                ..
            } if *grace_ms == 60_000 && !*end_session && ids == &vec![id(1), id(2)]
        )),
        "the server holds the owning terminals: {frames:?}"
    );
    no_terminations(&frames);
}

#[test]
fn closing_slots_follow_a_missing_projection_but_never_a_reassigned_view() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    rt.update(|d, _| {
        let top = d.connection.topology.as_mut().unwrap();
        let index = top
            .agent_sessions
            .iter()
            .position(|a| a.id == id(41))
            .unwrap();
        let mut agent = top.agent_sessions.remove(index);
        assert!(d.closing_slots(&[id(1)]).contains(&id(41)));
        agent.parent = Some(id(2));
        agent.native_id = Some("ses_reassigned".into());
        d.connection
            .topology
            .as_mut()
            .unwrap()
            .agent_sessions
            .push(agent);
        assert!(!d.closing_slots(&[id(1)]).contains(&id(41)));
    });
}

#[test]
fn server_closing_a_terminal_retires_its_shown_projected_native_view() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().unwrap()),
        [id(41), id(42)]
    );
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, tx| {
        assert!(d.apply(&client, ended(1), tx));
    });

    assert!(shown(&rt).is_none(), "the closed native view is dropped");
    assert_eq!(
        rt.state
            .connection
            .wanted
            .as_ref()
            .map(|(wanted, _)| wanted),
        Some(&id(42)),
        "the surviving split pane is chosen"
    );
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().unwrap()),
        [id(42)]
    );
    assert!(!rt.state.connection.tabs.presentations.contains_key(&id(1)));
    assert!(rt.state.connection.tabs.presentations.contains_key(&id(2)));
    assert!(!rt.state.connection.tabs.recent.contains(&id(41)));
    for n in [1, 41] {
        assert!(!rt.state.connection.others.contains_key(&id(n)));
    }
    let frames = crate::wire_fixture::outbound(&client);
    no_terminations(&frames);
}

#[test]
fn server_closing_an_unshown_terminal_retires_its_projected_native_view() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().unwrap()),
        [id(41), id(42)]
    );
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, tx| {
        d.apply(&client, ended(1), tx);
    });

    assert_eq!(shown(&rt), Some(id(42)), "the shown sibling stays");
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().unwrap()),
        [id(42)]
    );
    assert!(rt.state.connection.wanted.is_none());
    assert!(!rt.state.connection.tabs.presentations.contains_key(&id(1)));
    assert!(rt.state.connection.tabs.presentations.contains_key(&id(2)));
    for n in [1, 41] {
        assert!(!rt.state.connection.others.contains_key(&id(n)));
    }
    assert!(!rt.state.connection.tabs.recent.contains(&id(41)));
    let frames = crate::wire_fixture::outbound(&client);
    no_terminations(&frames);
}

#[test]
fn server_closing_a_terminal_cancels_its_pending_projected_view() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);
    rt.update(|d, _| {
        d.connection.shown = None;
        d.connection.wanted = Some((id(41), std::time::Instant::now()));
        d.connection.layout = Some(LayoutNode::Leaf(id(41)));
    });

    rt.update(|d, tx| {
        assert!(d.apply(&client, ended(1), tx));
    });

    assert!(
        rt.state
            .connection
            .wanted
            .as_ref()
            .is_none_or(|(wanted, _)| wanted != &id(41)),
        "the pending projected view is cancelled"
    );
    assert!(rt.state.connection.layout.is_none());
    assert_native_views_retired(&rt, &[1, 41]);
    let frames = crate::wire_fixture::outbound(&client);
    no_terminations(&frames);
}

#[test]
fn retiring_a_native_view_never_closes_its_terminal() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    let client = rt.state.connection.client.clone().expect("client");
    let _ = crate::wire_fixture::outbound(&client);

    rt.update(|d, _| assert!(d.retire_terminals(vec![id(41)])));

    assert_eq!(shown(&rt), Some(id(41)));
    assert!(rt.state.connection.wanted.is_none());
    let frames = crate::wire_fixture::outbound(&client);
    assert!(
        frames.is_empty(),
        "nothing is sent for a native view: {frames:?}"
    );
}
