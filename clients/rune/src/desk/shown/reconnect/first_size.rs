//! The first pane a phone shows on a connection (an app launch, every
//! reconnect) comes with its session's `ATTACH`, which carries no size per
//! terminal. On a server with `features_ext2.ATTACH_SIZE` the phone's size
//! goes just ahead of that `ATTACH`, so the one screen sent is already the
//! phone's and no resize follows it (`phux-4hqmt.5`). Without the bit the
//! size goes right behind, as before.

use std::sync::Arc;

use phux_client_runtime::Runtime;
use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery};
use phux_protocol::caps::{ServerCapabilities, ServerFeatureExt2, ServerFeatureExt2Set};
use phux_protocol::wire::frame::{Command, CommandValue, FrameKind, RolePolicy};
use phux_wire_fixtures::HelloOk;

use super::{snapshot, terminal};
use crate::test_support::drive::poll_at;
use crate::wire_fixture::{answer, attached, bootstrap, outbound};

/// Where the terminal's size and the session's `ATTACH` sit in `frames`.
fn order(frames: &[FrameKind]) -> (Option<usize>, Option<usize>) {
    let resize = frames.iter().position(
        |frame| matches!(frame, FrameKind::ResizeTerminal { terminal_id, .. } if *terminal_id == terminal()),
    );
    let attach = frames
        .iter()
        .position(|frame| matches!(frame, FrameKind::Attach { .. }));
    (resize, attach)
}

fn resizes(frames: &[FrameKind]) -> usize {
    frames
        .iter()
        .filter(|frame| matches!(frame, FrameKind::ResizeTerminal { terminal_id, .. } if *terminal_id == terminal()))
        .count()
}

fn sizes(frames: &[FrameKind]) -> Vec<(u16, u16)> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::ResizeTerminal {
                terminal_id,
                cols,
                rows,
                ..
            } if *terminal_id == terminal() => Some((*cols, *rows)),
            _ => None,
        })
        .collect()
}

/// A phone launched cold, then reconnected, to a server with or without
/// `ATTACH_SIZE`; per connection, the frames up to its `ATTACH` and those
/// after the server's screen (at the size sent, else the server's 80x24).
fn connect_twice(sized: bool) -> Vec<(Vec<FrameKind>, Vec<FrameKind>)> {
    // The options `sessions::connect` dials with, as far as they matter here.
    let client = Arc::new(Runtime::embedded(ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        viewport: (0, 0),
        attach: None,
        attach_role: Some(RolePolicy::PRIMARY),
        ..ControlOptions::default()
    }));
    let mut desk = crate::test_support::window().with_phone(true);
    desk.link.heard = true;
    desk.connection.client = Some(Arc::clone(&client));
    let env = rune::Env::new(true, 2.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (393.0, 852.0), env);
    let ext2 = if sized {
        ServerFeatureExt2Set::with(&[ServerFeatureExt2::AttachSize])
    } else {
        ServerFeatureExt2Set::new()
    };
    let mut rounds = Vec::new();
    for round in 1..=2u64 {
        client.with_control(ControlPlane::connection_opened);
        poll_at(&mut rt, 1.0);
        let _ = outbound(&client);
        let hello = HelloOk::new(vec![1; 16], ServerCapabilities::new()).features_ext2(ext2);
        client.feed(hello.build()).unwrap();
        let first = outbound(&client);
        let mut opening = Vec::new();
        match first.iter().find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::GetState { .. },
            } => Some(*request_id),
            _ => None,
        }) {
            Some(inventory) => answer(&client, inventory, CommandValue::State(snapshot())),
            // The same incarnation re-attached the session straight away.
            None => opening.extend(first),
        }
        for _ in 0..3 {
            poll_at(&mut rt, 0.1);
            opening.extend(outbound(&client));
        }
        let attach_id = crate::wire_fixture::attach_id(&opening).expect("the session's ATTACH");
        let size = opening.iter().find_map(|frame| match frame {
            FrameKind::ResizeTerminal { cols, rows, .. } if sized => Some([*cols, *rows]),
            _ => None,
        });
        attached(&client, attach_id, snapshot());
        bootstrap(
            &client,
            &terminal(),
            [round; 2],
            size.unwrap_or([80, 24]),
            b"hi",
        );
        client.feed(FrameKind::AttachReady { attach_id }).unwrap();
        let mut after = Vec::new();
        for _ in 0..3 {
            poll_at(&mut rt, 0.1);
            after.extend(outbound(&client));
        }
        rounds.push((opening, after));
        client.with_control(|control| control.connection_lost(None));
        poll_at(&mut rt, 1.0);
    }
    rounds
}

#[test]
fn the_first_pane_on_a_connection_sends_its_size_ahead_of_the_session_attach() {
    for (round, (opening, after)) in connect_twice(true).iter().enumerate() {
        let (resize, attach) = order(opening);
        assert!(
            resize.is_some() && resize < attach,
            "connection {round}: the size goes ahead of the ATTACH: {opening:?}"
        );
        assert_eq!(resizes(opening), 1, "connection {round}: {opening:?}");
        // A re-ATTACH queued by the runtime itself is no longer pending
        // when the phone first fits the pane, so the phone may repeat the
        // size: never another one.
        let sent = sizes(opening);
        assert!(
            sizes(after).iter().all(|size| sent.contains(size)),
            "connection {round}: the screen came at that size: {after:?}"
        );
    }
}

#[test]
fn without_attach_size_the_first_pane_resizes_after_the_session_attach() {
    for (round, (opening, after)) in connect_twice(false).iter().enumerate() {
        let (resize, attach) = order(opening);
        assert!(attach.is_some(), "connection {round}: {opening:?}");
        assert!(
            resize.is_none_or(|resize| Some(resize) > attach),
            "connection {round}: nothing goes ahead: {opening:?}"
        );
        assert!(
            resizes(opening) + resizes(after) > 0,
            "connection {round}: the follow-up resize runs: {opening:?} {after:?}"
        );
    }
}
