//! Native event route, never a private effect-handler success counter.
use super::fixture::{Package, invoke, until, window};
use crate::desk::Desk;
use crate::features::plugins::dialogue::Waiting;
use phux_plugin::wire::{Effect, PluginPanePlacement};
use phux_protocol::wire::frame::{FrameKind, SpawnError, SpawnResult};

fn pending(d: &Desk) -> Option<u32> {
    match d.plugins.dialogue.as_ref()?.waiting {
        Some(Waiting::Open { spawn, .. }) => Some(spawn),
        Some(Waiting::Overlay { .. }) => d.connection.popup.pending_request(),
        _ => None,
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
        .feed(FrameKind::ResourceSpawned {
            request_id: request,
            result: SpawnResult::Err(SpawnError::Unknown(
                phux_protocol::wire::UnreadableResult::from_wire(vec![254]),
            )),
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
        assert!(frames.iter().any(|frame| matches!(frame, FrameKind::SpawnResource { request_id, resource: None, .. } if *request_id == request)), "invocation spawn must be native once-only admission");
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
            !frames
                .iter()
                .any(|frame| matches!(frame, FrameKind::SpawnResource { .. })),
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
        .feed(FrameKind::ResourceSpawned {
            request_id: request,
            result: SpawnResult::Ok(super::fixture::id(3)),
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
