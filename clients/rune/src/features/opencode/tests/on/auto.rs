//! Opening OpenCode in a terminal with the auto-view lab on switches to the
//! native timeline once; a manual Terminal return stays, and a background
//! terminal never takes focus.

use phux_config_core::labs::OPENCODE_AUTO_VIEW;
use phux_protocol::ids::{ResourceId, ResourceKind, SessionId, WindowId};
use phux_protocol::wire::frame::CommandValue;
use phux_protocol::wire::info::{
    AgentFacet, ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo,
};
use phux_wire_fixtures::command_value;
use rune::Runtime;

use super::*;
use crate::test_support::PHONE;

fn desktop(auto: bool) -> (Replica, Runtime<Desk>) {
    let replica = endpoint_server();
    let mut desk = replica.window();
    replica.show(&mut desk);
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    desk.labs
        .flags
        .insert(OPENCODE_AUTO_VIEW.to_owned(), auto);
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        SIZE,
        rune::Env::new(true, SCALE),
    );
    rt.on_key = Some(Desk::key);
    list_agents_on(&replica.client, &replica.terminal, &[]);
    settle(&mut rt);
    (replica, rt)
}

fn phone(auto: bool) -> (Replica, Runtime<Desk>) {
    let replica = endpoint_server();
    let mut desk = replica.window().with_phone(true);
    desk.settings_open = false;
    replica.show(&mut desk);
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    desk.labs
        .flags
        .insert(OPENCODE_AUTO_VIEW.to_owned(), auto);
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, PHONE, rune::Env::new(true, SCALE));
    rt.on_key = Some(Desk::key);
    list_agents_on(&replica.client, &replica.terminal, &[]);
    settle(&mut rt);
    (replica, rt)
}

fn list_twice(replica: &Replica, second: &ResourceId, agents: &[(ResourceId, &ResourceId, &str, &str)]) {
    let window = WindowId::new(1);
    let session = SessionId::new(1);
    let mut resources = vec![
        ResourceInfo::new(replica.terminal.clone(), window, 120, 40).with_session(Some(session)),
        ResourceInfo::new(second.clone(), window, 120, 40).with_session(Some(session)),
    ];
    resources.extend(agents.iter().map(|(id, parent, provider, native)| {
        ResourceInfo::resource(id.clone(), ResourceKind::AgentSession)
            .with_session(Some(session))
            .with_title(Some("Embed the timeline".to_owned()))
            .with_parent(Some((*parent).clone()))
            .with_agent(Some(
                AgentFacet::new(*provider, "working").with_native_id(Some((*native).to_owned())),
            ))
    }));
    let snapshot = SessionSnapshot::new(session, window, replica.terminal.clone())
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![WindowInfo::new(window, session, "shell")])
        .with_resources(resources);
    let request = replica
        .client
        .with_control(phux_client_runtime::control::ControlPlane::refresh_topology)
        .expect("a topology request");
    replica
        .client
        .feed(command_value(request, CommandValue::State(snapshot)))
        .expect("the snapshot");
}

#[test]
fn default_off_leaves_a_new_conversation_on_its_terminal() {
    let (replica, mut rt) = desktop(false);
    list_agent(&replica.client, &replica.terminal, "opencode");
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(rt.find("opencode-entry").is_some());
}

#[test]
fn auto_view_switches_a_new_conversation_and_a_manual_terminal_return_stays() {
    let (replica, mut rt) = desktop(true);
    list_agent(&replica.client, &replica.terminal, "opencode");
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    writes::press(&mut rt, "opencode-open-terminal");
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    let second = ResourceId::local(73);
    list_agents_on(
        &replica.client,
        &replica.terminal,
        &[
            (agent(), "opencode", NATIVE),
            (second.clone(), "opencode", "ses_second"),
        ],
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&second));
    writes::press(&mut rt, "opencode-open-terminal");
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn a_conversation_seen_before_the_lab_turns_on_does_not_bounce_back() {
    let (replica, mut rt) = desktop(false);
    list_agent(&replica.client, &replica.terminal, "opencode");
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    rt.update(|d, _| {
        d.labs.flags.insert(OPENCODE_AUTO_VIEW.to_owned(), true);
        d.show(&agent(), "work");
    });
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    writes::press(&mut rt, "opencode-open-terminal");
    settle(&mut rt);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
}

#[test]
fn a_background_terminals_conversation_does_not_steal_focus() {
    let replica = Replica::spread(120, 40, 2, 1, endpoint_caps());
    let second = ResourceId::local(2);
    let agent_id = ResourceId::local(50);
    list_twice(&replica, &second, &[]);
    let mut desk = replica.window();
    replica.show(&mut desk);
    desk.labs.flags.insert(OPENCODE_TIMELINE.to_owned(), true);
    desk.labs
        .flags
        .insert(OPENCODE_AUTO_VIEW.to_owned(), true);
    let mut rt = crate::test_support::runtime(
        desk,
        crate::ui::view,
        SIZE,
        rune::Env::new(true, SCALE),
    );
    rt.on_key = Some(Desk::key);
    settle(&mut rt);
    list_twice(
        &replica,
        &second,
        &[(agent_id, &second, "opencode", "ses_background")],
    );
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    rt.update(|d, _| d.show(&second, "work"));
    settle(&mut rt);
    assert_eq!(
        rt.state.shown_resource(),
        Some(&second),
        "the already-listed background conversation stays on its terminal"
    );
}

#[test]
fn phone_auto_view_flips_a_shown_terminal_and_a_manual_return_stays() {
    let (replica, mut rt) = phone(true);
    list_agent(&replica.client, &replica.terminal, "opencode");
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    writes::press(&mut rt, "opencode-open-terminal");
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
}

#[test]
fn phone_auto_view_ignores_a_conversation_started_behind_a_page() {
    let (replica, mut rt) = phone(true);
    rt.update(|d, _| d.open_phone_sessions());
    settle(&mut rt);
    list_agent(&replica.client, &replica.terminal, "opencode");
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(rt.state.phone_page().is_some());
    rt.update(|d, _| d.close_phone_navigation());
    settle(&mut rt);
    assert_eq!(
        rt.state.shown_resource(),
        Some(&replica.terminal),
        "a page covered the terminal, so it was not the terminal on screen"
    );
}
