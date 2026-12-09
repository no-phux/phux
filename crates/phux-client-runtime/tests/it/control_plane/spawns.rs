//! Session switches and spawns: what is attached, replayed, or sized.

use super::*;

#[test]
fn live_session_switch_uses_the_same_socket_and_preserves_home_pumps() {
    let mut plane = home();
    refresh_to(&mut plane, two_session_snapshot(false));

    let _ = plane.take_outbound(); // Metadata discovery belongs to the refresh.
    assert!(!plane.attach_session(AttachTarget::ByName("beta".to_owned())));
    assert_eq!(plane.attached_session(), Some(1));
    assert_eq!(plane.selected_session(), Some(2));
    let switched = outbound(&mut plane);
    assert_eq!(switched.len(), 2, "one attach and its required resize");
    assert!(matches!(
        &switched[0],
        FrameKind::Command {
            command: Command::AttachResource { terminal_id, .. },
            ..
        } if *terminal_id == ResourceId::local(8)
    ));
    assert!(matches!(
        &switched[1],
        FrameKind::ResizeTerminal { terminal_id, .. }
            if *terminal_id == ResourceId::local(8)
    ));

    assert!(!plane.attach_session(AttachTarget::ByName("main".to_owned())));
    assert_eq!(plane.selected_session(), Some(1));
    assert!(
        outbound(&mut plane).is_empty(),
        "home already rides the session pumps, and beta stays warm"
    );

    assert!(!plane.attach_session(AttachTarget::ByName("beta".to_owned())));
    assert_eq!(plane.selected_session(), Some(2));
    assert!(
        outbound(&mut plane).is_empty(),
        "going back to a warm session asks for nothing"
    );
}

/// `main` (the home terminal) and three foreign sessions, one terminal each:
/// `s2` holds terminal 2, `s3` terminal 3, `s4` terminal 4.
fn four_sessions() -> SessionSnapshot {
    let sessions = (1..=4).map(|n| {
        let name = if n == 1 {
            "main".to_owned()
        } else {
            format!("s{n}")
        };
        SessionInfo::new(SessionId::new(n), name)
    });
    let windows = (1..=4).map(|n| WindowInfo::new(WindowId::new(n), SessionId::new(n), "shell"));
    let id = |n| {
        if n == 1 {
            terminal()
        } else {
            ResourceId::local(n)
        }
    };
    let resources = (1..=4).map(|n| ResourceInfo::new(id(n), WindowId::new(n), 20, 4));
    SessionSnapshot::new(SessionId::new(1), WindowId::new(1), terminal())
        .with_sessions(sessions.collect())
        .with_windows(windows.collect())
        .with_resources(resources.collect())
}

fn detached(frames: &[FrameKind]) -> Vec<ResourceId> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::DetachResource { terminal_id },
                ..
            } => Some(terminal_id.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn the_two_foreign_sessions_viewed_last_stay_streamed() {
    let mut plane = home();
    refresh_to(&mut plane, four_sessions());
    let _ = plane.take_outbound();
    for name in ["s2", "s3", "s4"] {
        assert!(!plane.attach_session(AttachTarget::ByName(name.to_owned())));
        assert!(
            detached(&outbound(&mut plane)).is_empty(),
            "{name}: the two left last stay warm"
        );
    }
    assert!(!plane.attach_session(AttachTarget::ByName("main".to_owned())));
    assert_eq!(
        detached(&outbound(&mut plane)),
        vec![ResourceId::local(2)],
        "the oldest falls out of the warm two"
    );
}

fn attached(frames: &[FrameKind]) -> Vec<ResourceId> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::AttachResource { terminal_id, .. },
                ..
            } => Some(terminal_id.clone()),
            _ => None,
        })
        .collect()
}

fn resized(frames: &[FrameKind]) -> Vec<ResourceId> {
    frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::ResizeTerminal { terminal_id, .. } => Some(terminal_id.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_prefetch_streams_without_resizing_until_its_session_is_opened() {
    let mut plane = home();
    refresh_to(&mut plane, four_sessions());
    let _ = plane.take_outbound();
    let two = ResourceId::local(2);
    assert_ne!(plane.prefetch_terminal(&two), 0);
    let asked = outbound(&mut plane);
    assert_eq!(attached(&asked), vec![two.clone()]);
    assert!(
        resized(&asked).is_empty(),
        "no geometry vote ahead of a pick"
    );
    assert_eq!(plane.prefetch_terminal(&two), 0, "asked once");

    assert!(!plane.attach_session(AttachTarget::ByName("s2".to_owned())));
    let opened = outbound(&mut plane);
    assert!(attached(&opened).is_empty(), "already streaming");
    assert_eq!(
        resized(&opened),
        vec![two.clone()],
        "opened, it takes the viewport"
    );
    assert!(!plane.is_prefetched(&two));
    assert!(!plane.release_prefetch(&two), "an opened stream stays");
}

#[test]
fn a_prefetch_of_a_stream_on_its_way_keeps_its_geometry() {
    let mut plane = home();
    refresh_to(&mut plane, four_sessions());
    let _ = plane.take_outbound();
    assert!(!plane.attach_session(AttachTarget::ByName("s2".to_owned())));
    let _ = outbound(&mut plane);
    let two = ResourceId::local(2);
    assert_eq!(plane.prefetch_terminal(&two), 0, "the switch asked already");
    assert!(!plane.is_prefetched(&two));
}

#[test]
fn a_prefetch_nobody_opens_is_released_and_forgotten_with_its_connection() {
    let mut plane = home();
    refresh_to(&mut plane, four_sessions());
    let _ = plane.take_outbound();
    let three = ResourceId::local(3);
    assert_ne!(plane.prefetch_terminal(&three), 0);
    let _ = outbound(&mut plane);
    assert!(plane.release_prefetch(&three));
    assert_eq!(detached(&outbound(&mut plane)), vec![three.clone()]);
    assert!(!plane.is_prefetched(&three));

    let four = ResourceId::local(4);
    assert_ne!(plane.prefetch_terminal(&four), 0);
    plane.connection_opened();
    assert!(!plane.is_prefetched(&four), "a new connection forgets it");
}

#[test]
fn a_picked_up_foreign_pane_is_not_attached_again_on_session_switch() {
    let mut plane = home();
    refresh_to(&mut plane, two_session_snapshot(false));
    let _ = plane.take_outbound();

    plane
        .feed(FrameKind::Event {
            terminal: Some(ResourceId::local(8)),
            event: phux_protocol::wire::frame::AgentEvent::ResourceSpawned {
                kind: phux_protocol::ResourceKind::Terminal,
                parent: None,
            },
            stamp: None,
        })
        .expect("foreign spawn event");
    let pickup = plane.take_outbound();
    assert_eq!(
        pickup
            .iter()
            .map(|frame| decode(frame))
            .filter(|frame| matches!(
                frame,
                FrameKind::Command {
                    command: Command::AttachResource { terminal_id, .. },
                    ..
                } if *terminal_id == ResourceId::local(8)
            ))
            .count(),
        1
    );

    assert!(!plane.attach_session(AttachTarget::ByName("beta".to_owned())));
    assert!(
        outbound(&mut plane).into_iter().all(|frame| !matches!(
            frame,
            FrameKind::Command {
                command: Command::AttachResource { terminal_id, .. },
                ..
            } if terminal_id == ResourceId::local(8)
        )),
        "session switch must reuse the existing foreign stream"
    );
}

#[test]
fn own_spawns_are_never_attached_a_second_time() {
    let mut plane = home();
    let request_id = plane.spawn_terminal(SpawnRequest::default());
    let _ = plane.take_outbound();
    plane
        .feed(FrameKind::ResourceSpawned {
            request_id,
            result: SpawnResult::Ok(ResourceId::local(9)),
        })
        .expect("own spawn reply");
    let _ = plane.take_outbound();
    refresh_to(&mut plane, two_session_snapshot(true));

    assert!(!plane.attach_session(AttachTarget::ByName("beta".to_owned())));
    let frames = outbound(&mut plane);
    assert!(frames.iter().any(|frame| matches!(
        frame,
        FrameKind::Command {
            command: Command::AttachResource { terminal_id, .. },
            ..
        } if *terminal_id == ResourceId::local(8)
    )));
    assert!(!frames.iter().any(|frame| match frame {
        FrameKind::Command {
            command: Command::AttachResource { terminal_id, .. },
            ..
        }
        | FrameKind::ResizeTerminal { terminal_id, .. } => {
            *terminal_id == ResourceId::local(9)
        }
        _ => false,
    }));
}

#[test]
fn keyed_spawn_replays_after_lost_reply_with_the_same_key_and_correlation() {
    let mut plane = idempotent_home();

    let request_id = plane.spawn_terminal(SpawnRequest::default());
    let sent = plane.take_outbound();
    assert_eq!(sent.len(), 1);
    let FrameKind::SpawnResource {
        resource: Some(resource),
        ..
    } = decode(&sent[0])
    else {
        panic!("spawn must carry a resource key");
    };
    assert!(resource.idempotency_key.is_some());
    plane.connection_lost(Some("socket closed after send".to_owned()));
    plane.connection_opened();
    let _ = plane.take_outbound();
    assert!(!plane.take_events().iter().any(|event| matches!(event,
        Event::TerminalSpawned { request_id: id, .. } if *id == request_id
    )));
    plane
        .feed(hello_ok_with(&[ServerFeature::SpawnIdempotency]))
        .unwrap();
    finish_reconnected_attach(&mut plane);
    let replayed = plane.take_outbound();
    assert!(replayed.iter().any(|frame| *frame == sent[0]));
    plane
        .feed(FrameKind::ResourceSpawned {
            request_id,
            result: SpawnResult::Replayed {
                id: ResourceId::local(9),
                instance: None,
            },
        })
        .unwrap();
    assert!(plane.take_events().iter().any(|event| matches!(event,
        Event::TerminalSpawned { request_id: id, terminal_id: Some(id_value), error: None }
            if *id == request_id && *id_value == ResourceId::local(9)
    )));
}

#[test]
fn a_connection_without_a_geometry_vote_never_sizes_terminals_implicitly() {
    let mut plane = ControlPlane::new(
        std::time::Instant::now(),
        ControlOptions {
            attach: Some(AttachTarget::ByName("main".to_owned())),
            viewport: (0, 0),
            ..ControlOptions::default()
        },
    );
    assert!(!plane.votes_on_geometry());
    reopen(&mut plane, hello_ok(PROTOCOL_VERSION.patch));
    let attach = outbound(&mut plane)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::Attach {
                attach_id,
                viewport,
                ..
            } => Some((attach_id, viewport)),
            _ => None,
        })
        .expect("ATTACH");
    assert_eq!((attach.1.cols, attach.1.rows), (0, 0));
    attach_with_history(&mut plane, attach.0, b"home", None);
    let _ = plane.take_events();
    let _ = plane.take_outbound();

    let _ = plane.spawn_terminal(SpawnRequest::default());
    let spawned = outbound(&mut plane)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::SpawnResource { initial_size, .. } => Some(initial_size),
            _ => None,
        })
        .expect("SPAWN_RESOURCE");
    assert_eq!(spawned, None, "the server's default size applies");

    refresh_to(&mut plane, two_session_snapshot(false));
    let _ = plane.take_outbound();
    assert_ne!(plane.attach_terminal(&ResourceId::local(8)), 0);
    assert!(
        !plane
            .take_outbound()
            .into_iter()
            .any(|frame| matches!(decode(&frame), FrameKind::ResizeTerminal { .. })),
        "a foreign attach is not reflowed to a viewport",
    );
}
