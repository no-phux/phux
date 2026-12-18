//! Sessions can publish the conversation before its guardian's split arrives.

use super::*;
use crate::{mobile, test_support};
use phux_client_core::layout::{ArrangementDoc, Group, LayoutState};
use phux_client_runtime::control::ControlPlane;

const ROW: &str = "phone-session-pane-@3";

fn list(client: &Client, guardian: u32, native: &str, title: &str) {
    let session = SessionId::new(1);
    let window = WindowId::new(1);
    let terminal = |id, cwd: &str| {
        ResourceInfo::new(ResourceId::local(id), window, 120, 40)
            .with_session(Some(session))
            .with_cwd(Some(cwd.to_owned()))
    };
    let agent = AgentFacet::new("opencode", "working").with_native_id(Some(native.to_owned()));
    let conversation = ResourceInfo::resource(ResourceId::local(3), ResourceKind::AgentSession)
        .with_session(Some(session))
        .with_title(Some(title.to_owned()))
        .with_parent(Some(ResourceId::local(guardian)))
        .with_agent(Some(agent));
    let state = SessionSnapshot::new(session, window, ResourceId::local(1))
        .with_sessions(vec![SessionInfo::new(session, "fixture")])
        .with_windows(vec![WindowInfo::new(window, session, "shell")])
        .with_resources(vec![
            terminal(1, "/fixture/home"),
            terminal(2, "/fixture/work"),
            conversation,
        ]);
    let request = client.with_control(ControlPlane::refresh_topology).unwrap();
    client
        .feed(command_value(request, CommandValue::State(state)))
        .unwrap();
}

fn split() -> LayoutNode {
    LayoutNode::Split {
        dir: SplitDir::Vertical,
        ratio: 0.5,
        left: Box::new(LayoutNode::Leaf(ResourceId::local(1))),
        right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
    }
}

fn arrange(client: &Client) {
    let state = LayoutState {
        tree: Some(split()),
        ..LayoutState::default()
    };
    let group = Group::with_id([1; 16], "split".to_owned(), state);
    test_support::arranged::arrange(client, 2, &ArrangementDoc::from_groups(vec![group]));
}

fn frame(rt: &mut Runtime<Desk>) {
    mobile::before_frame(rt);
    rt.frame(1.0 / 60.0);
}

fn first_press(preloaded: bool) -> (Replica, Runtime<Desk>) {
    let caps = test_support::terminal::organized(endpoint_caps());
    let replica = Replica::with_capabilities(120, 40, 2, caps);
    list(&replica.client, 2, NATIVE, "Original");
    if preloaded {
        arrange(&replica.client);
    }
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    desk.connection.layout = Some(split());
    desk.native = Some(mobile::Platform::test());
    let spec = rune::AppSpec {
        setup: None,
        ..crate::app_spec(PHONE, PHONE)
    };
    let mut rt = rune::App::new(spec)
        .init(move || desk)
        .headless_runtime(PHONE, rune::Env::new(true, SCALE));
    frame(&mut rt);
    assert!(mobile::press(&mut rt, "phone-back"));
    frame(&mut rt);
    let tree = rt.accessibility_json();
    let row = crate::ui::keyed(&tree, ROW).expect("first Sessions frame");
    assert!(!tree.to_string().contains(NATIVE));
    assert!(
        row["actions"]
            .as_array()
            .unwrap()
            .iter()
            .any(|a| a == "click")
    );
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert_eq!(
        !rt.state.connection.tabs.by_session[&1].is_empty(),
        preloaded
    );
    assert!(mobile::accessibility_action(&mut rt, ROW, "click"));
    test_support::assert_no_typing(&replica.client);
    (replica, rt)
}

fn opens(replica: &Replica, rt: &mut Runtime<Desk>) {
    for _ in 0..20 {
        frame(rt);
    }
    assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(3)));
    assert!(rt.state.phone_page().is_none());
    assert_eq!(
        rt.state.connection.tabs.by_session[&1][0].resources,
        [ResourceId::local(1), ResourceId::local(2)]
    );
    test_support::assert_no_typing(&replica.client);
}

#[test]
fn first_press_survives_the_guardians_split_arriving() {
    let (replica, mut rt) = first_press(false);
    arrange(&replica.client);
    opens(&replica, &mut rt);
}

#[test]
fn a_new_title_keeps_the_press() {
    let (replica, mut rt) = first_press(true);
    list(&replica.client, 2, NATIVE, "Renamed");
    opens(&replica, &mut rt);
    assert_eq!(
        rt.state
            .addressable_of(&ResourceId::local(3))
            .unwrap()
            .label,
        "Renamed"
    );
}

fn replacement_requires_a_fresh_press(guardian: u32, native: &str) {
    let (replica, mut rt) = first_press(true);
    list(&replica.client, guardian, native, "Original");
    for _ in 0..20 {
        frame(&mut rt);
        assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
        assert!(rt.state.phone_sessions_open());
        assert!(rt.state.connection.wanted.is_none());
        assert!(rt.state.phone_picking().is_none());
    }
    let row = rt.state.addressable_of(&ResourceId::local(3)).unwrap();
    let agent = row.agent.unwrap();
    assert_eq!(agent.guardian, Some(ResourceId::local(guardian)));
    assert_eq!(agent.native_id.as_deref(), Some(native));
    test_support::assert_no_typing(&replica.client);
    assert!(mobile::accessibility_action(&mut rt, ROW, "click"));
    opens(&replica, &mut rt);
}

#[test]
fn a_new_conversation_requires_its_own_press() {
    replacement_requires_a_fresh_press(2, "ses_replacement");
}

#[test]
fn a_new_guardian_requires_its_own_press() {
    replacement_requires_a_fresh_press(1, NATIVE);
}

#[test]
fn needs_you_and_the_session_can_both_list_the_conversation() {
    let (replica, mut rt) = phone_window_on(endpoint_server(), true, true, &[]);
    let waiting = test_support::server::agent_named(agent(), "OpenCode", "blocked");
    rt.update(|d, _| {
        d.activities.apply(&waiting, &[]);
    });
    sessions(&mut rt);
    let key = format!("phone-needs-you-pane-{}", agent());
    assert!(agent_row(&rt).is_some());
    assert!(mobile::accessibility_action(&mut rt, &key, "click"));
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.state.phone_page().is_none());
    test_support::assert_no_typing(&replica.client);
}

#[test]
fn the_paired_terminal_is_a_separate_button_at_largest_type() {
    let (replica, mut rt) = phone_window_full(
        endpoint_server(),
        true,
        true,
        &[],
        PHONE,
        true,
        Some("UICTContentSizeCategoryAccessibilityXXXL"),
    );
    assert!(open_from_sessions(&mut rt));
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    sessions(&mut rt);
    let key = format!("phone-session-pane-{}", replica.terminal);
    let tree = rt.accessibility_json();
    for id in [&key, &phone_row()] {
        assert_eq!(crate::ui::keyed(&tree, id).unwrap()["role"], "button");
    }
    assert!(mobile::accessibility_action(&mut rt, &key, "click"));
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(rt.state.phone_page().is_none());
    test_support::assert_no_typing(&replica.client);
}
