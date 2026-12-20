//! Successful openings carry their source-qualified session into the next action.
use super::*;
use crate::test_support::{
    self,
    drive::poll_at,
    terminal::{Replica, organized},
};
use crate::wire_fixture::outbound;
use phux_client_runtime::control::ControlPlane;
use phux_protocol::caps::ServerCapabilities;
use phux_protocol::ids::{SessionId, SessionKey, WindowId};
use phux_protocol::wire::frame::{Command, CommandValue, ErrorCode, FrameKind, SpawnResult};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn two_sessions() -> Replica {
    Replica::spread(80, 24, 2, 2, organized(ServerCapabilities::new()))
}

fn window(replica: &Replica) -> Desk {
    let mut desk = replica.window();
    desk.settings.tab_bar = phux_config_core::rune::TabBar::Hidden;
    desk.show(&id(1), "budget");
    assert_eq!(replica.client.selected_session(), Some(1));
    outbound(&replica.client);
    desk
}

fn header_spawn(desk: &mut Desk, client: &Client) -> u32 {
    let key = client.topology().unwrap().session(2).unwrap().key.unwrap();
    desk.new_terminal_in_session(key);
    let frames = outbound(client);
    let spawns: Vec<_> = frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::SpawnResource {
                request_id,
                owner_terminal,
                ..
            } => Some((*request_id, owner_terminal)),
            _ => None,
        })
        .collect();
    let [(request, owner)] = spawns.as_slice() else {
        panic!("one actual spawn: {frames:?}");
    };
    assert_eq!(owner.as_ref(), Some(&id(2)), "durable header chooses s2");
    *request
}

fn complete(replica: &Replica, desk: Desk, request: u32) -> rune::Runtime<Desk> {
    replica
        .client
        .feed(FrameKind::ResourceSpawned {
            request_id: request,
            result: SpawnResult::Ok(id(2)),
        })
        .unwrap();
    let mut rt = test_support::app(desk, test_support::SIZE, 1.0);
    poll_at(&mut rt, 1.0);
    assert_eq!(rt.state.shown_resource(), Some(&id(2)));
    assert!(rt.state.connection.pending_spawns.is_empty());
    rt
}

#[test]
fn a_ready_header_spawn_updates_the_actual_session_and_titlebar() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let request = header_spawn(&mut desk, &replica.client);
    let rt = complete(&replica, desk, request);
    assert_eq!(rt.state.selected_session_name().as_deref(), Some("s2"));
    assert!(rt.state.window_title().ends_with(" — s2"));
    assert!(
        rt.elements().iter().any(|element| {
            element.path.contains("titlebar-lane") && element.text.as_deref() == Some("s2")
        }),
        "the actual drawn caption names the selected target session"
    );
}

#[test]
fn ordinary_new_terminal_after_a_ready_header_spawn_targets_that_session() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let request = header_spawn(&mut desk, &replica.client);
    let mut rt = complete(&replica, desk, request);
    outbound(&replica.client);
    rt.update(|desk, _| desk.new_terminal());
    let frames = outbound(&replica.client);
    let owners: Vec<_> = frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::SpawnResource { owner_terminal, .. } => Some(owner_terminal.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(
        owners,
        vec![Some(id(2))],
        "ordinary spawn must stay in s2, not the old attached session"
    );
}

#[test]
fn folded_sidebar_plus_targets_the_current_session_without_an_arrangement() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let request = header_spawn(&mut desk, &replica.client);
    let mut rt = complete(&replica, desk, request);
    rt.update(|d, _| d.set_sidebar_open(false));
    test_support::drive::settle(&mut rt);
    assert!(rt.state.connection.tabs.list.is_empty());
    outbound(&replica.client);
    let (x, y) = rt.find("tab-new").expect("New tab beside the caption");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    test_support::drive::settle(&mut rt);
    let owners: Vec<_> = outbound(&replica.client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::SpawnResource { owner_terminal, .. } => Some(owner_terminal),
            _ => None,
        })
        .collect();
    assert_eq!(owners, [Some(id(2))]);
    assert_eq!(replica.client.selected_session(), Some(2));
}

#[test]
fn ordinary_new_tab_after_a_ready_header_spawn_targets_and_places_in_that_session() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let request = header_spawn(&mut desk, &replica.client);
    let mut rt = complete(&replica, desk, request);
    outbound(&replica.client);
    rt.update(|desk, _| desk.new_tab());
    let frames = outbound(&replica.client);
    let requests: Vec<_> = frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::SpawnResource {
                request_id,
                owner_terminal,
                ..
            } => Some((*request_id, owner_terminal)),
            _ => None,
        })
        .collect();
    let [(request, owner)] = requests.as_slice() else {
        panic!("one new tab: {frames:?}")
    };
    assert_eq!(
        owner.as_ref(),
        Some(&id(2)),
        "Cmd+T's production new_tab path targets s2"
    );
    let key = replica.client.topology().unwrap().session(2).unwrap().key;
    assert_eq!(rt.state.connection.pending_splits[request].0, key);
}

#[test]
fn an_unknown_header_key_is_inert() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let choice = desk.connection.view_choice;
    desk.new_terminal_in_session(SessionKey::new([9; 16]).unwrap());
    assert!(outbound(&replica.client).is_empty());
    assert_eq!(replica.client.selected_session(), Some(1));
    assert_eq!(desk.shown_resource(), Some(&id(1)));
    assert_eq!(desk.connection.view_choice, choice);
}

#[test]
fn a_delayed_spawn_after_an_explicit_choice_does_not_steal_session_context() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let request = header_spawn(&mut desk, &replica.client);
    desk.show(&id(1), "budget");
    replica
        .client
        .feed(FrameKind::ResourceSpawned {
            request_id: request,
            result: SpawnResult::Ok(id(2)),
        })
        .unwrap();
    let mut rt = test_support::app(desk, test_support::SIZE, 1.0);
    poll_at(&mut rt, 1.0);
    assert_eq!(rt.state.shown_resource(), Some(&id(1)));
    assert_eq!(rt.state.selected_session_name().as_deref(), Some("budget"));
    assert!(rt.state.connection.pending_spawns.is_empty());
}

#[test]
fn a_refused_or_old_epoch_spawn_cannot_adopt_a_session() {
    for server in [None, Some(1), Some(2)] {
        let replica = two_sessions();
        let mut desk = window(&replica);
        let request = header_spawn(&mut desk, &replica.client);
        if let Some(server) = server {
            replica
                .client
                .feed(FrameKind::ResourceSpawned {
                    request_id: request,
                    result: SpawnResult::Ok(id(2)),
                })
                .unwrap();
            replica.replace_server(server);
        } else {
            crate::wire_fixture::refuse(
                &replica.client,
                request,
                ErrorCode::InvalidCommand,
                "spawn denied",
            );
        }
        let mut rt = test_support::app(desk, test_support::SIZE, 1.0);
        poll_at(&mut rt, 1.0);
        assert_ne!(rt.state.shown_resource(), Some(&id(2)));
        assert_eq!(replica.client.selected_session(), Some(1));
        assert!(rt.state.connection.pending_spawns.is_empty());
    }
}

#[test]
fn a_ready_retained_view_also_adopts_its_qualified_session() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let view = desk.create_view(&replica.client, &id(2)).unwrap();
    desk.connection.others.insert(id(2), Some(view));
    desk.want_automatic(id(2));
    assert!(desk.open_wanted(&replica.client));
    assert_eq!(desk.shown_resource(), Some(&id(2)));
    assert_eq!(replica.client.selected_session(), Some(2));
    assert_eq!(desk.connection.shown.as_ref().unwrap().view, Some(view));
}

#[test]
fn an_already_shown_view_repairs_context_without_replacing_the_view_or_choice() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let view = desk.create_view(&replica.client, &id(2)).unwrap();
    desk.connection.shown = Some(Shown {
        resource: id(2),
        view: Some(view),
    });
    desk.want_automatic(id(2));
    let choice = desk.connection.view_choice;
    assert!(!desk.open_wanted(&replica.client));
    assert_eq!(replica.client.selected_session(), Some(2));
    assert_eq!(desk.connection.shown.as_ref().unwrap().view, Some(view));
    assert_eq!(desk.connection.view_choice, choice);
}

fn advertise_unstreamed(client: &Client) {
    let request = client.with_control(ControlPlane::refresh_topology).unwrap();
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), id(1))
        .with_sessions(vec![
            SessionInfo::new(SessionId::new(1), "budget"),
            SessionInfo::new(SessionId::new(2), "s2"),
        ])
        .with_windows(
            (1..=2)
                .map(|n| {
                    WindowInfo::new(WindowId::new(n), SessionId::new(n), "shell")
                        .with_active_resource(Some(id(n)))
                })
                .collect(),
        )
        .with_resources(
            (1..=3)
                .map(|n| {
                    let session = if n == 1 { 1 } else { 2 };
                    ResourceInfo::new(id(n), WindowId::new(session), 80, 24)
                        .with_session(Some(SessionId::new(session)))
                })
                .collect(),
        );
    crate::wire_fixture::answer(client, request, CommandValue::State(snapshot));
}

#[test]
fn an_unstreamed_spawn_selects_then_opens_its_own_admitted_stream() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let request = header_spawn(&mut desk, &replica.client);
    advertise_unstreamed(&replica.client);
    replica
        .client
        .feed(FrameKind::ResourceSpawned {
            request_id: request,
            result: SpawnResult::Ok(id(3)),
        })
        .unwrap();
    let mut rt = test_support::app(desk, test_support::SIZE, 1.0);
    poll_at(&mut rt, 1.0);
    assert_eq!(replica.client.selected_session(), Some(2));
    assert_eq!(
        rt.state.connection.wanted.as_ref().map(|(id, _)| id),
        Some(&id(3))
    );
    assert!(
        replica
            .client
            .with_control(|control| control.terminal_is_admitted(&id(3))),
        "a successful spawn already admits its stream; no redundant attach"
    );
    crate::wire_fixture::bootstrap(&replica.client, &id(3), [9; 2], [80, 24], b"new terminal");
    poll_at(&mut rt, 1.0);
    assert_eq!(rt.state.shown_resource(), Some(&id(3)));
    assert_eq!(rt.state.selected_session_name().as_deref(), Some("s2"));
}

#[test]
fn a_captured_terminal_opens_on_its_next_generation_in_its_own_session() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    desk.want_automatic(id(2)); // Capture the original, already streamed source.
    crate::wire_fixture::bootstrap(&replica.client, &id(2), [9; 2], [80, 24], b"next");
    outbound(&replica.client);
    assert!(desk.open_wanted(&replica.client));
    assert_eq!(desk.shown_resource(), Some(&id(2)));
    assert_eq!(replica.client.selected_session(), Some(2));
    assert!(desk.connection.wanted.is_none());
}

#[test]
fn automatic_ready_opening_keeps_the_returning_resource_and_last_choice() {
    let replica = two_sessions();
    let mut desk = window(&replica);
    let returning = phux_protocol::ids::ResourceKey::new([7; 16]).unwrap();
    desk.connection.resources.returning = Some(returning);
    let choice = desk.connection.view_choice;
    desk.want_automatic(id(2));
    assert!(desk.open_wanted(&replica.client));
    assert_eq!(replica.client.selected_session(), Some(2));
    assert_eq!(desk.connection.resources.returning, Some(returning));
    assert_eq!(desk.connection.view_choice, choice);
}

fn retained_target(replica: &Replica, already_shown: bool) -> (Desk, ViewId) {
    let mut desk = window(replica);
    let view = desk.create_view(&replica.client, &id(2)).unwrap();
    if already_shown {
        desk.drop_shown(&replica.client);
        desk.connection.shown = Some(Shown {
            resource: id(2),
            view: Some(view),
        });
    } else {
        desk.connection.others.insert(id(2), Some(view));
    }
    desk.want_automatic(id(2));
    (desk, view)
}

fn assert_no_target_attach(client: &Client) {
    let frames = outbound(client);
    assert!(
        frames
            .iter()
            .all(|frame| !matches!(frame, FrameKind::Attach { .. })
                && !matches!(frame, FrameKind::Command {
                            command: Command::AttachResource { terminal_id, .. }, ..
                        } if *terminal_id == id(2)
                )),
        "old intent must not attach a replacement session: {frames:?}"
    );
}

#[test]
fn retained_and_shown_old_intents_cannot_select_after_an_epoch_replacement() {
    for (already_shown, server) in [(false, 1), (true, 1), (false, 2), (true, 2)] {
        let replica = two_sessions();
        let (mut desk, _) = retained_target(&replica, already_shown);
        let choice = desk.connection.view_choice;
        replica.replace_server(server);
        assert_eq!(replica.client.selected_session(), Some(1));
        outbound(&replica.client);
        // Exercise the fast path before polling can prune a retired lease.
        desk.select_wanted_session(&replica.client, &id(2));
        assert_eq!(desk.connection.view_choice, choice);
        assert_eq!(desk.open_wanted(&replica.client), !already_shown);
        assert_eq!(replica.client.selected_session(), Some(1));
        assert_no_target_attach(&replica.client);
        // Retained focus has always advanced choice once; adoption never does.
        let focused_choice = choice + u64::from(!already_shown);
        assert_eq!(desk.connection.view_choice, focused_choice);
        let mut rt = test_support::app(desk, test_support::SIZE, 1.0);
        poll_at(&mut rt, 1.0);
        assert_eq!(replica.client.selected_session(), Some(1));
        assert_eq!(rt.state.connection.view_choice, focused_choice);
        assert_no_target_attach(&replica.client);
    }
}

#[test]
fn an_in_place_rebootstrap_keeps_retained_and_shown_leases_and_session_authority() {
    for already_shown in [false, true] {
        let replica = two_sessions();
        let (mut desk, view) = retained_target(&replica, already_shown);
        let returning = phux_protocol::ids::ResourceKey::new([7; 16]).unwrap();
        desk.connection.resources.returning = Some(returning);
        let choice = desk.connection.view_choice;
        crate::wire_fixture::bootstrap(&replica.client, &id(2), [9; 2], [80, 24], b"replacement");
        assert!(
            replica
                .client
                .acquire_view(view)
                .unwrap()
                .text()
                .contains("replacement")
        );
        assert!(
            !desk.drop_dead_views(&replica.client),
            "in-place replacement retains the lease"
        );
        assert_eq!(desk.open_wanted(&replica.client), !already_shown);
        assert_eq!(replica.client.selected_session(), Some(2));
        assert_eq!(desk.connection.shown.as_ref().unwrap().view, Some(view));
        assert_eq!(
            desk.connection.view_choice,
            choice + u64::from(!already_shown)
        );
        assert_eq!(desk.connection.resources.returning, Some(returning));
        assert!(replica.client.acquire_view(view).is_some());
    }
}
