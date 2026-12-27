//! Split placement, focus and stale native identities.
use super::*;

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
fn phone_session_return_ignores_a_reparented_conversation() {
    reparented(true, Desk::phone_session);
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
