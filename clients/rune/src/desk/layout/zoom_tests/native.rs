//! Split placement, focus and stale native identities.
use super::*;

mod navigation;
mod retirement;

fn native_window() -> Runtime<Desk> {
    let mut rt = window();
    go(&mut rt, |rt| rt.update(|d, _| add_agents(d)));
    rt
}

fn add_agents(d: &mut Desk) {
    use phux_client_runtime::control::{AgentSessionDescriptor, ResourceDescriptor};
    let topology = d.connection.topology.as_mut().unwrap();
    for n in [1, 2] {
        topology.agent_sessions.push(AgentSessionDescriptor {
            id: id(n + 40),
            parent: Some(id(n)),
            provider: Some("opencode".into()),
            native_id: Some(format!("ses_split_{n}")),
            state: Some("working".into()),
        });
        topology.resources.push(ResourceDescriptor {
            id: id(n + 40),
            kind: phux_protocol::ids::ResourceKind::AgentSession,
            session_id: 1,
            parent: Some(id(n)),
            title: Some(format!("Agent {n}")),
            cells: None,
        });
    }
}

#[test]
fn a_foreign_sibling_cannot_hide_the_only_valid_conversation() {
    let mut rt = native_window();
    go(&mut rt, |rt| {
        rt.update(|d, _| {
            d.focus_pane(&id(1));
            let top = d.connection.topology.as_mut().unwrap();
            top.agent_sessions
                .iter_mut()
                .find(|a| a.id == id(42))
                .unwrap()
                .parent = Some(id(1));
            let other = top.resources.iter_mut().find(|r| r.id == id(42)).unwrap();
            other.parent = Some(id(1));
            other.session_id = 2;
        });
    });
    go(&mut rt, |rt| {
        let (x, y) = rt.find("opencode-entry").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    });
    assert_eq!(shown(&rt), Some(id(41)));
}

#[test]
fn returning_after_focusing_another_split_uses_the_last_visited_sibling() {
    let mut rt = native_window();
    go(&mut rt, |rt| {
        rt.update(|d, _| {
            let top = d.connection.topology.as_mut().unwrap();
            top.agent_sessions
                .iter_mut()
                .find(|a| a.id == id(42))
                .unwrap()
                .parent = Some(id(1));
            top.resources
                .iter_mut()
                .find(|r| r.id == id(42))
                .unwrap()
                .parent = Some(id(1));
        });
    });
    for n in [41, 1, 42, 1, 2, 1] {
        go(&mut rt, |rt| rt.update(|d, _| d.show(&id(n), "phux")));
        assert_eq!(shown(&rt), Some(id(n)));
    }
    go(&mut rt, |rt| {
        let (x, y) = rt.find("opencode-entry").unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    });
    assert_eq!(shown(&rt), Some(id(42)));
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn each_split_switches_in_its_own_header_without_changing_its_neighbor() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.focus_pane(&id(1))));
    let peer = format!("opencode-entry-{}", id(2));
    let before = crate::ui::element(&rt, &peer).rect;
    for (key, expected) in [(peer.as_str(), id(42)), ("opencode-open-terminal", id(2))] {
        go(&mut rt, |rt| {
            let (x, y) = rt.find(key).expect(key);
            rt.pointer_down(x, y);
            rt.pointer_up(x, y);
        });
        assert_eq!(
            leaves(rt.state.connection.layout.as_ref().unwrap()),
            [id(1), expected.clone()]
        );
        assert_eq!(rt.state.shown_resource(), Some(&expected));
    }
    assert_eq!(crate::ui::element(&rt, "opencode-entry").rect, before);
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn native_views_keep_split_geometry_and_terminal_leases() {
    let mut rt = native_window();
    let views = [1, 2].map(|n| rt.state.view_of(&id(n)).unwrap());
    let tab = rt.state.shown_tab();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    let layout = |d: &Desk| leaves(d.connection.layout.as_ref().unwrap());
    assert_eq!(layout(&rt.state), [id(41), id(2)]);
    assert_eq!(rt.state.keyboard(), Some((&id(41), None)));
    assert_eq!(rt.state.shown_tab(), tab);
    let width = rt.state.pane_area(&id(1)).unwrap()[0];
    go(&mut rt, |rt| {
        rt.update(|d, _| d.drag_divider(vec![], 0.65, true));
    });
    assert!(rt.state.pane_area(&id(1)).unwrap()[0] > width);
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
    assert_eq!(layout(&rt.state), [id(41), id(42)]);
    for key in ["pane-mode", "pane-mode-current", "opencode-open-terminal"] {
        assert!(rt.find(key).is_some(), "{key}");
        assert!(rt.find(&format!("{key}-{}", id(41))).is_some(), "{key}");
    }
    rt.set_viewport((1320.0, 820.0), crate::test_support::SCALE);
    settle_springs(&mut rt);
    assert_eq!(rt.state.keyboard(), Some((&id(42), None)));
    assert!(!rt.state.layout_is_stale());
    assert_eq!([1, 2].map(|n| rt.state.view_of(&id(n)).unwrap()), views);
    go(&mut rt, |rt| rt.update(|d, _| d.select_tab(1)));
    assert_eq!(layout(&rt.state), [id(3)]);
    go(&mut rt, |rt| rt.update(|d, _| d.select_tab(0)));
    assert_eq!(layout(&rt.state), [id(41), id(42)]);
    assert_eq!(rt.state.keyboard(), Some((&id(42), None)));
    go(&mut rt, |rt| {
        rt.update(|d, _| {
            let client = d.connection.client.clone().unwrap();
            let (_, doc) = d.arrangement(&client).unwrap();
            assert_eq!(
                leaves(doc.active_group().unwrap().tree.as_ref().unwrap()),
                [id(1), id(2)]
            );
            d.show(&id(1), "phux");
        });
    });
    assert_eq!(layout(&rt.state), [id(1), id(42)]);
    assert!(rt.state.view_of(&id(1)).is_some());
    assert!(rt.state.view_of(&id(2)).is_some());
    rt.update(|d, _| {
        d.focus_pane(&id(42));
        assert_eq!(d.keyboard(), Some((&id(42), None)));
        d.split(SplitDir::Vertical);
        assert!(
            d.connection
                .pending_splits
                .values()
                .any(|(_, place)| place == &Some((id(2), SplitDir::Vertical)))
        );
    });
}

#[test]
fn session_return_checks_the_original_terminal_and_native_identity() {
    for reused in [false, true] {
        let mut rt = native_window();
        go(&mut rt, |rt| rt.update(|d, _| d.show(&id(42), "phux")));
        rt.update(|d, _| {
            let topology = d.connection.topology.as_mut().unwrap();
            let pane = topology
                .panes
                .iter_mut()
                .find(|p| p.terminal_id == id(3))
                .unwrap();
            pane.session_id = 2;
            pane.session_name = "website".into();
            topology
                .resources
                .iter_mut()
                .find(|r| r.id == id(3))
                .unwrap()
                .session_id = 2;
            d.show(&id(3), "website");
            assert_eq!(d.displayed_session(), Some(2));
            if reused {
                let topology = d.connection.topology.as_mut().unwrap();
                let agent = topology
                    .agent_sessions
                    .iter_mut()
                    .find(|a| a.id == id(42))
                    .unwrap();
                agent.parent = Some(id(1));
                agent.native_id = Some("new-conversation".into());
            }
            assert_eq!(
                d.session_pane(1),
                Some(id(2)),
                "prefetch the original terminal"
            );
            d.show_session("phux");
        });
        assert_eq!(shown(&rt), Some(id(if reused { 2 } else { 42 })));
    }
}

#[test]
fn phone_session_return_ignores_a_reparented_conversation() {
    reparented(true, Desk::phone_session);
}

#[test]
fn desktop_session_return_ignores_a_reparented_conversation() {
    reparented(false, Desk::show_session);
}

fn reparented(phone: bool, select: fn(&mut Desk, &str)) {
    let mut rt = Scene::organized_over(4, str::to_owned).window(phone);
    rt.update(|d, _| {
        add_agents(d);
        d.show(&id(41), "phux");
        d.relayout();
        assert_eq!(d.shown_resource(), Some(&id(41)));
        assert_eq!(d.companion(&id(41)), Some((&id(1), "ses_split_1")));
        select(d, "website");
        assert_eq!(d.shown_resource(), Some(&id(4)));
        assert_eq!(d.tab_presentation(&id(1)), &id(if phone { 1 } else { 41 }));
        let topology = d.connection.topology.as_mut().unwrap();
        topology
            .agent_sessions
            .iter_mut()
            .find(|a| a.id == id(41))
            .unwrap()
            .parent = Some(id(2));
        topology
            .resources
            .iter_mut()
            .find(|r| r.id == id(41))
            .unwrap()
            .parent = Some(id(2));
        assert_eq!(d.companion(&id(41)), Some((&id(2), "ses_split_1")));
        assert_eq!(d.session_pane(1), Some(id(1)));
        select(d, "phux");
    });
    assert_eq!(shown(&rt), Some(id(1)));
    assert!(rt.state.connection.wanted.is_none());
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn closing_a_projected_view_restores_its_terminal_and_keeps_the_other_split() {
    let mut rt = native_window();
    go(&mut rt, |rt| rt.update(|d, _| d.show(&id(41), "phux")));
    go(&mut rt, |rt| rt.update(|d, _| d.focus_pane(&id(2))));
    go(&mut rt, |rt| rt.update(|d, _| d.close_resource(id(41))));
    assert_eq!(
        leaves(rt.state.connection.layout.as_ref().unwrap()),
        [id(1), id(2)]
    );
    assert!(rt.state.pending.is_none());
    assert!(rt.state.view_of(&id(1)).is_some());
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn explicit_native_leaf_is_not_projected_twice() {
    let mut rt = native_window();
    rt.update(|d, _| {
        d.show(&id(41), "phux");
        let mut tree = split(1, 41);
        d.project_views(&mut tree);
        assert_eq!(leaves(&tree), [id(1), id(41)]);
    });
}

#[test]
fn stale_companions_do_not_follow_reused_ids() {
    let mut rt = native_window();
    rt.update(|d, _| {
        d.show(&id(41), "phux");
        d.relayout();
        d.focus_pane(&id(2));
        d.relayout();
        assert_eq!(d.tab_presentation(&id(1)), &id(41));
        let topology = d.connection.topology.as_mut().unwrap();
        topology
            .agent_sessions
            .iter_mut()
            .find(|a| a.id == id(41))
            .unwrap()
            .native_id = Some("ses_reused".into());
        assert_eq!(d.tab_presentation(&id(1)), &id(1));
        d.relayout();
        assert_eq!(
            leaves(d.connection.layout.as_ref().unwrap()),
            [id(1), id(2)]
        );
        let topology = d.connection.topology.as_mut().unwrap();
        topology
            .resources
            .iter_mut()
            .find(|r| r.id == id(41))
            .unwrap()
            .session_id = 99;
        assert!(d.companion(&id(41)).is_none());
        d.show(&id(42), "phux");
        d.relayout();
        d.focus_pane(&id(1));
        d.connection.view_server = Some(vec![2; 16]);
        d.relayout();
        assert_eq!(
            leaves(d.connection.layout.as_ref().unwrap()),
            [id(1), id(2)]
        );
    });
}
