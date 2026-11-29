//! The listener registry's calls and events on the control plane.

use super::service_http::{ready, sent_request_id};
use super::*;

use phux_client_runtime::control::forward::{ForwardError, ListenerEvent, listener_event};
use phux_protocol::caps::{ServerFeatureExt2, ServerFeatureExt2Set};
use phux_protocol::forward::{
    ForwardDirection, ForwardListener, ForwardOp, ForwardSpec, MAX_FORWARD_ADDR_BYTES,
};
use phux_protocol::wire::frame::AgentEvent;

/// A plane whose server advertises TCP forwarding, and the registry when
/// `registry`.
fn plane(registry: bool) -> ControlPlane {
    let ext2: &[ServerFeatureExt2] = if registry {
        &[ServerFeatureExt2::ForwardRegistry]
    } else {
        &[]
    };
    let hello = server_hello()
        .features_ext(ServerFeatureExtSet::with(&[ServerFeatureExt::ForwardTcp]))
        .features_ext2(ServerFeatureExt2Set::with(ext2))
        .build();
    let mut plane = opened(ControlOptions::default(), hello);
    let _ = plane.take_outbound();
    plane
}

fn spec() -> ForwardSpec {
    ForwardSpec {
        listen_host: "localhost".to_owned(),
        listen_port: 0,
        host: "localhost".to_owned(),
        port: 3000,
    }
}

fn listener(id: u64) -> ForwardListener {
    ForwardListener {
        id,
        direction: ForwardDirection::Remote,
        client_id: 1,
        client_name: "phux-forward".to_owned(),
        spec: spec(),
        since_ms: 1,
        traffic: None,
    }
}

/// The op of the command `plane` just sent, and its request id.
fn sent_op(plane: &mut ControlPlane) -> (u32, ForwardOp) {
    match sent_request_id(plane) {
        (request_id, Command::Forward { op }) => (request_id, op),
        (_, other) => panic!("expected a FORWARD command, got {other:?}"),
    }
}

#[test]
fn listen_announce_list_and_stop_resolve_their_calls() {
    let mut plane = plane(true);
    assert!(plane.forward_registry_supported());

    let listen = plane.forward_listen(spec()).unwrap();
    let (request_id, op) = sent_op(&mut plane);
    assert_eq!(op, ForwardOp::Listen { spec: spec() });
    let value = CommandValue::ForwardListener(Box::new(listener(4)));
    answer(&mut plane, request_id, CommandResult::OkWith(value));
    assert_eq!(ready(listen).unwrap(), listener(4));

    let announce = plane.forward_announce(spec()).unwrap();
    let (request_id, op) = sent_op(&mut plane);
    assert_eq!(op, ForwardOp::Announce { spec: spec() });
    let value = CommandValue::ForwardListener(Box::new(listener(5)));
    answer(&mut plane, request_id, CommandResult::OkWith(value));
    assert_eq!(ready(announce).unwrap().id, 5);

    let list = plane.forward_list().unwrap();
    let (request_id, op) = sent_op(&mut plane);
    assert_eq!(op, ForwardOp::List);
    let all = vec![listener(4), listener(5)];
    let value = CommandValue::ForwardListeners(all.clone());
    answer(&mut plane, request_id, CommandResult::OkWith(value));
    assert_eq!(ready(list).unwrap(), all);

    let stop = plane.forward_stop(4).unwrap();
    let (request_id, op) = sent_op(&mut plane);
    assert_eq!(op, ForwardOp::Stop { listener: 4 });
    let gone = CommandResult::Error {
        code: ErrorCode::NotFound,
        message: "no forward listener 4".to_owned(),
    };
    answer(&mut plane, request_id, gone);
    assert!(matches!(
        ready(stop).unwrap_err(),
        ForwardError::Refused {
            code: ErrorCode::NotFound,
            ..
        }
    ));
}

/// An older server, or one with TCP forwarding but no registry, is sent
/// none of the registry's commands, and neither is an over-long one.
#[test]
fn a_server_without_the_registry_bit_is_sent_none_of_its_calls() {
    let mut older = plane(false);
    assert!(older.forward_supported() && !older.forward_registry_supported());
    assert_eq!(
        older.forward_listen(spec()).unwrap_err(),
        ForwardError::Unsupported
    );
    assert_eq!(
        older.forward_announce(spec()).unwrap_err(),
        ForwardError::Unsupported
    );
    assert_eq!(older.forward_list().unwrap_err(), ForwardError::Unsupported);
    assert_eq!(
        older.forward_stop(1).unwrap_err(),
        ForwardError::Unsupported
    );
    assert!(older.take_outbound().is_empty());

    let mut plane = plane(true);
    let over = ForwardSpec {
        host: "x".repeat(MAX_FORWARD_ADDR_BYTES + 1),
        ..spec()
    };
    assert_eq!(
        plane.forward_listen(over).unwrap_err(),
        ForwardError::Invalid
    );
    assert!(plane.take_outbound().is_empty());
}

#[test]
fn listener_events_surface_to_the_owner() {
    let mut plane = plane(true);
    let _ = plane.take_events();
    for event in [
        AgentEvent::ForwardAccepted {
            listener: 4,
            forward: 9,
        },
        AgentEvent::ForwardStopped { listener: 4 },
    ] {
        plane
            .feed(FrameKind::Event {
                terminal: None,
                event,
                stamp: None,
            })
            .unwrap();
    }
    let read: Vec<_> = plane
        .take_events()
        .iter()
        .filter_map(listener_event)
        .collect();
    assert_eq!(
        read,
        [
            ListenerEvent::Accepted {
                listener: 4,
                forward: 9
            },
            ListenerEvent::Stopped { listener: 4 },
        ]
    );
}
