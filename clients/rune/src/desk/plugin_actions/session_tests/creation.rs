//! Native event route, never a private effect-handler success counter.
use super::fixture::{Package, invoke, until, window};
use crate::desk::Desk;
use crate::features::plugins::dialogue::Waiting;
use phux_plugin::wire::{Effect, PluginPanePlacement};
use phux_protocol::wire::frame::{Command, CommandResult, ErrorCode, FrameKind};

fn pending(d: &Desk) -> Option<u32> {
    match d.plugins.dialogue.as_ref()?.waiting {
        Some(Waiting::Open { spawn, .. }) => Some(spawn),
        Some(Waiting::Overlay { .. }) => d.connection.popup.pending_request(),
        _ => None,
    }
}

#[test]
fn native_browsing_client_admits_normal_key_without_fabricating_attach_id() {
    let package = Package::new(vec![super::choices()]);
    let (client, mut rt) = super::fixture::browsing_window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| d.prompt.is_some())
    });
    let dialogue = rt.state.plugins.dialogue.as_ref().unwrap();
    assert_eq!(dialogue.scope.invoking, None);
    assert_eq!(dialogue.scope.context.client, None);
    assert!(dialogue.scope.owns(&client));
    let hello: serde_json::Value =
        serde_json::from_slice(&std::fs::read(package.dir.path().join("hello.json")).unwrap())
            .unwrap();
    assert!(hello["context"]["client"].is_null());
    let (stream, bootstrap) = dialogue.scope.screen_source.unwrap();
    crate::wire_fixture::bootstrap(
        &client,
        &super::fixture::id(1),
        [stream, bootstrap + 1],
        [41, 12],
        b"same execution after resize\r\n",
    );
    rt.update(|d, tx| {
        d.poll(0.5, tx);
    });
    assert!(
        rt.state.plugins.dialogue.is_some(),
        "same-stream resize must not retire the captured execution: {:?}",
        rt.state.notice
    );
    assert!(!super::super::session::screen_source_current(
        (1, 0),
        (2, 1)
    ));
    assert!(!super::super::session::screen_source_current(
        (1, 1),
        (1, 0)
    ));
    let (other, _) = super::fixture::browsing_window();
    rt.update(|d, tx| {
        d.connection.client = Some(other.clone());
        d.poll(1.0, tx);
    });
    assert!(
        rt.state.plugins.dialogue.is_none(),
        "identical public IDs cannot substitute another private runtime client"
    );
}

#[test]
fn native_stale_popup_preparation_failure_cannot_retire_successor_dialogue() {
    let package = Package::new(vec![super::choices()]);
    let (_, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| {
        d.plugins
            .dialogue
            .as_ref()
            .is_some_and(|d| d.prompt.is_some())
    });
    let serial = rt.state.plugins.dialogue.as_ref().unwrap().serial;
    rt.update(|d, _| d.plugin_popup_preparation_failed(serial + 1, "stale filesystem callback"));
    assert_eq!(rt.state.plugins.dialogue.as_ref().unwrap().serial, serial);
    assert!(rt.state.plugins.dialogue.as_ref().unwrap().prompt.is_some());
}

#[test]
fn native_cancelled_persistent_launch_settles_refusal_without_exhausting_retirement() {
    let package = Package::new(Vec::new());
    let (client, mut rt) = window();
    package.install(&mut rt);
    let pane = rt
        .state
        .plugins
        .actions
        .snapshot
        .as_ref()
        .unwrap()
        .entries
        .iter()
        .find(|entry| entry.id.local == "sidecar")
        .unwrap()
        .id
        .clone();
    for _ in 0..20 {
        rt.update(|desk, _| desk.launch_plugin_contribution(&pane));
        until(&mut rt, |desk| pending(desk).is_some());
        let request = pending(&rt.state).unwrap();
        assert!(
            rt.state
                .plugins
                .dialogue
                .as_ref()
                .unwrap()
                .session
                .is_none()
        );
        rt.update(|desk, _| desk.close_plugin_contribution());
        assert_eq!(rt.state.plugins.retiring.len(), 1);
        assert_eq!(
            rt.state.plugins.retiring[0].creations[0].request, request,
            "persistent launch must keep its reply correlation without termination authority"
        );
        client
            .feed(FrameKind::CommandResult {
                request_id: request,
                result: CommandResult::Refused(phux_protocol::wire::frame::Refusal::NotFound),
            })
            .unwrap();
        until(&mut rt, |desk| desk.plugins.retiring.is_empty());
        assert!(
            !crate::wire_fixture::outbound(&client)
                .iter()
                .any(|frame| matches!(
                    frame,
                    FrameKind::Command {
                        command: Command::ResourceTerminate { .. },
                        ..
                    }
                )),
            "persistent native launches never grant invocation termination authority"
        );
    }
}

#[test]
fn native_unknown_creation_reply_keeps_typed_status_and_private_courier() {
    let package = Package::new(vec![Effect::OpenPane {
        pane: "sidecar".into(),
        placement: PluginPanePlacement::Split,
    }]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| pending(d).is_some());
    let request = pending(&rt.state).unwrap();
    let courier = rt
        .state
        .plugins
        .dialogue
        .as_ref()
        .unwrap()
        .session
        .as_ref()
        .unwrap()
        .invocation_path()
        .to_path_buf();
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::Error {
                code: ErrorCode::Unknown(254),
                message: "unreadable native creation result".into(),
            },
        })
        .unwrap();
    until(&mut rt, super::done);
    assert_eq!(package.replies()[0]["result"]["status"], "unknown_delivery");
    assert_eq!(rt.state.plugins.retiring.len(), 1);
    assert_eq!(rt.state.plugins.retiring[0].unresolved.len(), 1);
    assert!(
        courier.is_dir(),
        "unknown delivery cannot release its private endpoint"
    );
}

#[test]
fn native_invocation_spawns_do_not_replay_after_disconnect_and_reconnect() {
    for placement in [PluginPanePlacement::Split, PluginPanePlacement::Overlay] {
        let package = Package::new(vec![Effect::OpenPane {
            pane: "sidecar".into(),
            placement,
        }]);
        let (client, mut rt) = window();
        package.install(&mut rt);
        invoke(&mut rt);
        until(&mut rt, |d| pending(d).is_some());
        let request = pending(&rt.state).unwrap();
        let frames = crate::wire_fixture::outbound(&client);
        assert!(frames.iter().any(|frame| matches!(frame, FrameKind::Command { request_id, command: Command::ResourceCreate { placement: None, .. } } if *request_id == request)), "invocation creation must use the native once-only command path with an immutable birth receipt");
        client.with_control(|control| control.connection_lost(None));
        until(&mut rt, super::done);
        let _ = crate::wire_fixture::outbound(&client);
        let connected = super::fixture::seed(client.clone());
        rt.update(|d, tx| {
            d.poll(2.0, tx);
        });
        rt.frame(0.016);
        let frames = crate::wire_fixture::outbound(&connected);
        assert!(
            !frames.iter().any(|frame| matches!(
                frame,
                FrameKind::SpawnResource { .. }
                    | FrameKind::Command {
                        command: Command::ResourceCreate { .. },
                        ..
                    }
            )),
            "retired invocation must not execute after reconnect"
        );
        assert!(rt.state.plugins.dialogue.is_none());
    }
}

#[test]
fn native_late_created_but_unwitnessed_reply_cannot_drop_courier() {
    let package = Package::new(vec![Effect::OpenPane {
        pane: "sidecar".into(),
        placement: PluginPanePlacement::Split,
    }]);
    let (client, mut rt) = window();
    package.install(&mut rt);
    invoke(&mut rt);
    until(&mut rt, |d| pending(d).is_some());
    let request = pending(&rt.state).unwrap();
    let courier = rt
        .state
        .plugins
        .dialogue
        .as_ref()
        .unwrap()
        .session
        .as_ref()
        .unwrap()
        .invocation_path()
        .to_path_buf();
    rt.update(|d, _| d.close_plugin_contribution());
    client
        .feed(FrameKind::CommandResult {
            request_id: request,
            result: CommandResult::Ok,
        })
        .unwrap();
    until(&mut rt, |d| {
        d.plugins
            .retiring
            .first()
            .is_some_and(|r| r.completed && !r.unresolved.is_empty())
    });
    assert!(
        courier.is_dir(),
        "a successful late creation is not proof its execution retired"
    );
    assert!(
        !crate::wire_fixture::outbound(&client)
            .iter()
            .any(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: phux_protocol::wire::frame::Command::KillResource { .. },
                    ..
                }
            )),
        "numeric IDs are not cleanup authority"
    );
}
