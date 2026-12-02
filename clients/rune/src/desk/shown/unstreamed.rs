//! A terminal the selected session lists but never streamed here, as one
//! moved in from another session is (#2223): showing it asks for its stream.

use std::sync::Arc;

use phux_client_runtime::Runtime;
use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery};
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{Command, CommandValue, FrameKind};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

use crate::desk::Desk;
use crate::wire_fixture::{answer, outbound as sent};

fn step(rt: &mut rune::Runtime<Desk>) {
    rt.update(|desk, tx| {
        desk.poll(1.0, tx);
    });
    rt.frame(1.0 / 60.0);
}

/// The selected session's inventory, listing `terminals`.
fn inventory_of(terminals: &[&ResourceId]) -> SessionSnapshot {
    let (session, window) = (SessionId::new(1), WindowId::new(1));
    let one = ResourceId::local(1);
    let shell = WindowInfo::new(window, session, "shell").with_active_resource(Some(one.clone()));
    SessionSnapshot::new(session, window, one)
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![shell])
        .with_resources(
            terminals
                .iter()
                .map(|id| ResourceInfo::new((*id).clone(), window, 80, 24))
                .collect(),
        )
}

/// The stream requests sent since the last look.
fn attaches(client: &phux_client_runtime::Client) -> Vec<(ResourceId, u32)> {
    sent(client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::AttachResource { terminal_id, .. },
                request_id,
            } => Some((terminal_id, request_id)),
            _ => None,
        })
        .collect()
}

/// A window connected to a server that lists terminal 1, then 1 and 2.
fn listed_but_unstreamed() -> (Arc<phux_client_runtime::Client>, rune::Runtime<Desk>) {
    let client = Arc::new(Runtime::embedded(ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }));
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(Arc::clone(&client));
    let mut rt = crate::test_support::app(desk, (1100.0, 720.0), 2.0);
    client.with_control(ControlPlane::connection_opened);
    let _ = client.take_outbound();
    client
        .feed(crate::wire_fixture::hello(1, false))
        .expect("hello");
    let inventory = sent(&client).iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::GetState { .. },
        } => Some(*request_id),
        _ => None,
    });
    let (one, two) = (ResourceId::local(1), ResourceId::local(2));
    answer(
        &client,
        inventory.expect("an inventory"),
        CommandValue::State(inventory_of(&[&one])),
    );
    step(&mut rt);
    // The server lists a second terminal, but never streams it here.
    let refresh = client
        .with_control(ControlPlane::refresh_topology)
        .expect("connected");
    answer(
        &client,
        refresh,
        CommandValue::State(inventory_of(&[&one, &two])),
    );
    step(&mut rt);
    (client, rt)
}

#[test]
fn showing_a_terminal_nothing_streams_asks_for_it() {
    let (client, mut rt) = listed_but_unstreamed();
    let two = ResourceId::local(2);
    assert!(
        attaches(&client).iter().all(|(id, _)| id != &two),
        "listed, never streamed"
    );
    rt.update(|desk, _| desk.show(&two.clone(), "work"));
    step(&mut rt);
    let requests = attaches(&client);
    let [(id, request)] = requests.as_slice() else {
        panic!("one stream request: {requests:?}")
    };
    assert_eq!(id, &two);
    step(&mut rt);
    assert!(attaches(&client).is_empty(), "asked once, not every drain");
    // Even a quiet, connected server cannot leave the window in an
    // actionless first-frame wait. Exercise the desktop render path.
    rt.update(|desk, tx| {
        desk.poll(10.0, tx);
    });
    rt.frame(1.0 / 60.0);
    assert!(rt.find("placeholder-choose-terminal").is_some());
    client
        .feed(FrameKind::CommandResult {
            request_id: *request,
            result: phux_protocol::wire::frame::CommandResult::Error {
                code: phux_protocol::wire::frame::ErrorCode::InvalidCommand,
                message: "stream unavailable".into(),
            },
        })
        .unwrap();
    step(&mut rt);
    step(&mut rt);
    assert!(
        attaches(&client).iter().all(|(id, _)| id != &two),
        "draining after a refusal must not resubmit the same request"
    );
    rt.update(|desk, _| desk.show(&two.clone(), "work"));
    assert!(
        attaches(&client).iter().any(|(id, _)| id == &two),
        "a fresh choice can retry"
    );
}
