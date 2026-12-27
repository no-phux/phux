//! Browsing connections (`attach: None`, as Rune connects) promote their first
//! session selection into a connection-level `ATTACH` on the live socket so
//! the server counts them as attached clients and tracks their view state.

use super::*;

fn browsing_ready() -> ControlPlane {
    browsing_ready_with(hello_ok(PROTOCOL_VERSION.patch))
}

fn browsing_ready_with(hello: FrameKind) -> ControlPlane {
    let mut plane = ControlPlane::new(
        std::time::Instant::now(),
        ControlOptions {
            viewport: (0, 0),
            attach: None,
            session_recovery: phux_client_runtime::control::SessionRecovery::CallerValidated,
            auto_attach_foreign_spawns: false,
            subscribe_agent_sessions: false,
            ..ControlOptions::default()
        },
    );
    reopen(&mut plane, hello);
    let request_id = outbound(&mut plane)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::GetState { .. },
            } => Some(request_id),
            _ => None,
        })
        .expect("browsing connection reads server state first");
    answer_state(&mut plane, request_id, two_session_snapshot(false));
    let _ = plane.take_outbound();
    assert_eq!(plane.status(), Status::Attached);
    assert_eq!(plane.attached_session(), None);
    assert_eq!(plane.selected_session(), None);
    plane
}

fn take_attach(plane: &mut ControlPlane) -> (u32, AttachTarget) {
    outbound(plane)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::Attach {
                attach_id, target, ..
            } => Some((attach_id, target)),
            _ => None,
        })
        .expect("promoted browsing selection must queue ATTACH")
}

#[test]
fn first_selection_on_a_browsing_connection_sends_session_attach_without_redial() {
    let mut plane = browsing_ready();

    assert!(!plane.attach_session(AttachTarget::ByName("main".to_owned())));
    assert_eq!(plane.selected_session(), Some(1));
    assert_eq!(plane.attached_session(), None);
    assert!(
        plane.terminal_attach_pending(&terminal()),
        "in-flight session ATTACH covers its session's terminals for ahead-of-frame resize"
    );
    assert!(!plane.terminal_attach_pending(&ResourceId::local(8)));

    let (attach_id, target) = take_attach(&mut plane);
    assert_eq!(target, AttachTarget::ById(SessionId::new(1)));

    // Calling attach_terminal for a pane already covered by the in-flight
    // session ATTACH must not queue a duplicate ATTACH_RESOURCE.
    assert_eq!(plane.attach_terminal(&terminal()), 0);
    assert!(outbound(&mut plane).is_empty());

    // Complete ATTACHED + bootstrap + ATTACH_READY.
    let snapshot = two_session_snapshot(false);
    plane.attached(attach_id, snapshot);
    let generation = u64::from(attach_id);
    empty_bootstrap(&mut plane, &terminal(), [generation, generation]);
    plane.feed(FrameKind::AttachReady { attach_id }).unwrap();

    assert_eq!(plane.attached_session(), Some(1));
    assert_eq!(plane.selected_session(), Some(1));
    assert!(!plane.terminal_attach_pending(&terminal()));
    assert!(plane.terminal_is_admitted(&terminal()));
    assert!(plane.input_ready(&terminal()));
}

fn switched_before_reply() -> (ControlPlane, u32) {
    let mut plane = browsing_ready();

    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(1))));
    let (attach_id, _) = take_attach(&mut plane);

    // User switches to session 2 before ATTACHED(session 1) lands.
    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(2))));
    assert_eq!(plane.selected_session(), Some(2));
    let attached_resources: Vec<_> = outbound(&mut plane)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::AttachResource { terminal_id, .. },
                ..
            } => Some(terminal_id),
            _ => None,
        })
        .collect();
    assert_eq!(attached_resources, vec![ResourceId::local(8)]);
    (plane, attach_id)
}

#[test]
fn switching_sessions_before_promoted_attach_answers_keeps_the_newer_selection() {
    let (mut plane, attach_id) = switched_before_reply();
    // ATTACHED for session 1 arrives: anchors attached_session without yanking
    // selected_session back from 2.
    plane.attached(attach_id, two_session_snapshot(false));
    let generation = u64::from(attach_id);
    empty_bootstrap(&mut plane, &terminal(), [generation, generation]);
    plane.feed(FrameKind::AttachReady { attach_id }).unwrap();

    assert_eq!(plane.attached_session(), Some(1));
    assert_eq!(plane.selected_session(), Some(2));
}

fn missing_session(request_id: Option<u32>) -> FrameKind {
    FrameKind::Error {
        request_id,
        code: ErrorCode::SessionNotFound,
        message: "session disappeared".to_owned(),
    }
}

#[test]
fn a_stale_refusal_promotes_the_newer_selection_once() -> Result<(), ControlError> {
    let (mut plane, first) = switched_before_reply();
    // A command can have the same numeric ID as the outstanding ATTACH.
    plane.feed(missing_session(Some(first)))?;
    assert!(outbound(&mut plane).is_empty());
    plane.feed(missing_session(None))?;
    assert_eq!(plane.selected_session(), Some(2));
    assert!(matches!(
        outbound(&mut plane).as_slice(),
        [FrameKind::Attach { attach_id, target: AttachTarget::ById(id), .. }]
            if *attach_id != first && id.get() == 2
    ));

    // If the newer selection also vanished, don't retry it.
    plane.feed(missing_session(None))?;
    assert_eq!(plane.status(), Status::Attached);
    assert_eq!(plane.selected_session(), None);
    assert!(outbound(&mut plane).is_empty());
    Ok(())
}

#[test]
fn a_fatal_refusal_never_promotes_the_newer_selection() {
    let (mut plane, _) = switched_before_reply();
    let result = plane.feed(FrameKind::Error {
        request_id: None,
        code: ErrorCode::VersionIncompatible,
        message: "incompatible".to_owned(),
    });
    assert!(matches!(result, Err(ControlError::Refused(_))));
    assert!(outbound(&mut plane).is_empty());
}

#[test]
fn refused_promoted_attach_keeps_browsing_alive_and_allows_attaching_another_session() {
    let mut plane = browsing_ready();

    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(1))));
    let _ = take_attach(&mut plane);

    plane.feed(missing_session(None)).expect("keep browsing");
    assert_eq!(plane.status(), Status::Attached);
    assert_eq!(plane.attached_session(), None);
    assert_eq!(plane.selected_session(), None);

    // Selecting a surviving session promotes with a fresh ATTACH.
    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(2))));
    let (_, target) = take_attach(&mut plane);
    assert_eq!(target, AttachTarget::ById(SessionId::new(2)));
}

#[test]
fn killed_session_clears_attach_so_selecting_another_session_reanchors_on_the_same_socket() {
    let (mut plane, attach_id) = negotiated();
    attach(&mut plane, attach_id, b"ready");
    refresh_to(&mut plane, two_session_snapshot(false));
    let _ = plane.take_outbound();

    plane
        .feed(FrameKind::Detached {
            reason: Some(DetachReason::SessionKilled),
            message: "session killed".to_owned(),
        })
        .expect("SessionKilled keeps the socket open");
    assert_eq!(plane.attached_session(), None);
    assert_eq!(plane.selected_session(), None);

    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(2))));
    let (next_attach_id, target) = take_attach(&mut plane);
    assert_ne!(next_attach_id, attach_id);
    assert_eq!(target, AttachTarget::ById(SessionId::new(2)));
}

/// `features_ext2.ATTACH_SIZE`: a size hinted for a pane a session switch
/// attaches rides its `ATTACH_RESOURCE`. A server without the bit gets the
/// attach it always got, and the caller resizes as before.
#[test]
fn a_hinted_size_rides_the_attach_only_to_a_server_that_takes_it() {
    use phux_protocol::caps::{ServerFeatureExt2, ServerFeatureExt2Set};
    use phux_protocol::wire::frame::AttachSize;
    let phone = AttachSize {
        cols: 44,
        rows: 30,
        cell_px: Some((18, 36)),
    };
    for supported in [false, true] {
        let ext2 = if supported {
            ServerFeatureExt2Set::with(&[ServerFeatureExt2::AttachSize])
        } else {
            ServerFeatureExt2Set::new()
        };
        let mut plane = browsing_ready_with(server_hello().features_ext2(ext2).build());
        assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(1))));
        let (attach_id, _) = take_attach(&mut plane);
        plane.attached(attach_id, two_session_snapshot(false));
        let _ = plane.take_outbound();

        // Session 2's pane is attached per terminal by the switch.
        let second = ResourceId::local(8);
        plane.set_attach_size(&second, phone);
        assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(2))));
        let sizes: Vec<_> = outbound(&mut plane)
            .into_iter()
            .filter_map(|frame| match frame {
                FrameKind::Command {
                    command:
                        Command::AttachResource {
                            terminal_id, size, ..
                        },
                    ..
                } => Some((terminal_id, size)),
                _ => None,
            })
            .collect();
        let carried = supported.then_some(phone);
        assert_eq!(sizes, vec![(second.clone(), carried)]);
        assert_eq!(plane.attach_sent_size(&second), carried);
    }
}

const fn phone_size() -> phux_protocol::wire::frame::AttachSize {
    phux_protocol::wire::frame::AttachSize {
        cols: 44,
        rows: 30,
        cell_px: Some((18, 36)),
    }
}

/// A browsing plane on a server with `ATTACH_SIZE`, home session 1 attached.
fn sized_server_home() -> ControlPlane {
    use phux_protocol::caps::{ServerFeatureExt2, ServerFeatureExt2Set};
    let ext2 = ServerFeatureExt2Set::with(&[ServerFeatureExt2::AttachSize]);
    let mut plane = browsing_ready_with(server_hello().features_ext2(ext2).build());
    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(1))));
    let (attach_id, _) = take_attach(&mut plane);
    plane.attached(attach_id, two_session_snapshot(false));
    let _ = plane.take_outbound();
    plane
}

/// The sizes the `ATTACH_RESOURCE`s just queued carry.
fn attach_sizes(
    plane: &mut ControlPlane,
) -> Vec<(ResourceId, Option<phux_protocol::wire::frame::AttachSize>)> {
    outbound(plane)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command:
                    Command::AttachResource {
                        terminal_id, size, ..
                    },
                ..
            } => Some((terminal_id, size)),
            _ => None,
        })
        .collect()
}

/// A sized attach lost with its connection: the attach after the redial
/// carries no size, so the size is not reported as sent and the caller
/// resizes. A resize then goes out.
#[test]
fn a_sized_attach_lost_with_its_connection_leaves_the_resize_to_the_caller() {
    let mut plane = sized_server_home();
    let second = ResourceId::local(8);
    plane.set_attach_size(&second, phone_size());
    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(2))));
    assert_eq!(plane.attach_sent_size(&second), Some(phone_size()));

    // The link drops before the server saw it; the redial re-reads state.
    reopen(
        &mut plane,
        server_hello()
            .features_ext2(phux_protocol::caps::ServerFeatureExt2Set::with(&[
                phux_protocol::caps::ServerFeatureExt2::AttachSize,
            ]))
            .build(),
    );
    let request_id = outbound(&mut plane)
        .into_iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::GetState { .. },
            } => Some(request_id),
            _ => None,
        })
        .expect("the redial reads server state");
    answer_state(&mut plane, request_id, two_session_snapshot(false));
    let _ = plane.take_outbound();

    assert_ne!(plane.attach_terminal(&second), 0);
    assert_eq!(attach_sizes(&mut plane), vec![(second.clone(), None)]);
    assert_eq!(plane.attach_sent_size(&second), None);
    // What a caller does with no size sent: the ahead-of-frame resize.
    plane.queue_frame(&FrameKind::ResizeTerminal {
        terminal_id: second.clone(),
        cols: 44,
        rows: 30,
        cell_px: Some((18, 36)),
    });
    assert!(outbound(&mut plane).iter().any(|frame| matches!(
        frame,
        FrameKind::ResizeTerminal { terminal_id, .. } if *terminal_id == second
    )));
}

/// A prefetch casts no geometry vote: a pending hint does not ride it, and
/// stays for the attach that opens the pane.
#[test]
fn a_prefetch_never_carries_a_pending_size() {
    let mut plane = sized_server_home();
    let second = ResourceId::local(8);
    plane.set_attach_size(&second, phone_size());
    assert_ne!(plane.prefetch_terminal(&second), 0);
    assert_eq!(attach_sizes(&mut plane), vec![(second.clone(), None)]);
    assert_eq!(plane.attach_sent_size(&second), None);
}

/// The first selection on a browsing connection anchors it with a session
/// `ATTACH`, which carries no size per terminal: a hinted pane of that
/// session has its size queued just ahead of it, on a server with
/// `ATTACH_SIZE` only, and reported sent only while that `ATTACH` is in
/// flight. A pane of another session, or a server without the bit, gets
/// nothing ahead, and the caller resizes as before.
#[test]
fn a_hinted_size_goes_just_ahead_of_the_first_session_attach() {
    use phux_protocol::caps::{ServerFeatureExt2, ServerFeatureExt2Set};
    for (supported, hinted) in [
        (false, terminal()),
        (true, ResourceId::local(8)),
        (true, terminal()),
    ] {
        let ext2 = if supported {
            ServerFeatureExt2Set::with(&[ServerFeatureExt2::AttachSize])
        } else {
            ServerFeatureExt2Set::new()
        };
        let mut plane = browsing_ready_with(server_hello().features_ext2(ext2).build());
        plane.set_attach_size(&hinted, phone_size());
        assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(1))));
        let frames = outbound(&mut plane);
        let resize = frames.iter().position(|frame| {
            *frame
                == FrameKind::ResizeTerminal {
                    terminal_id: terminal(),
                    cols: 44,
                    rows: 30,
                    cell_px: Some((18, 36)),
                }
        });
        let (attach, attach_id) = frames
            .iter()
            .enumerate()
            .find_map(|(at, frame)| match frame {
                FrameKind::Attach { attach_id, .. } => Some((at, *attach_id)),
                _ => None,
            })
            .expect("the session's ATTACH");
        let ahead = supported && hinted == terminal();
        assert_eq!(resize, ahead.then(|| attach - 1), "{frames:?}");
        assert_eq!(
            plane.attach_sent_size(&hinted),
            ahead.then_some(phone_size())
        );

        // Re-hinting the size on its way keeps it reported as sent.
        plane.set_attach_size(&hinted, phone_size());
        assert_eq!(
            plane.attach_sent_size(&hinted),
            ahead.then_some(phone_size())
        );
        plane.attached(attach_id, two_session_snapshot(false));
        assert_eq!(plane.attach_sent_size(&hinted), None, "no longer in flight");
    }
}

/// Answer every metadata read in `frames` with "nothing set".
fn answer_reads(plane: &mut ControlPlane, frames: &[FrameKind]) {
    for frame in frames {
        if let FrameKind::GetMetadata { request_id, .. } = frame {
            answer_metadata(plane, *request_id, None);
        }
    }
}

/// A browsing connection's inventory subscriptions survive its first ATTACH
/// (only a detach ends them, and DETACHED says so), so ATTACHED re-reads
/// only who is asking. Renewing every subscription cost a phone's resume
/// 96 frames up and 96 replies back for a dozen panes.
#[test]
fn attaching_keeps_the_inventory_subscriptions_and_rereads_only_asks() {
    let mut plane = ControlPlane::new(
        std::time::Instant::now(),
        ControlOptions {
            viewport: (0, 0),
            attach: None,
            session_recovery: phux_client_runtime::control::SessionRecovery::CallerValidated,
            auto_attach_foreign_spawns: false,
            subscribe_agent_sessions: false,
            ..ControlOptions::default()
        },
    );
    reopen(&mut plane, hello_ok(PROTOCOL_VERSION.patch));
    let request_id = state_read(&outbound(&mut plane)).expect("inventory read");
    answer_state(&mut plane, request_id, two_session_snapshot(false));
    let inventory = outbound(&mut plane);
    assert!(
        inventory
            .iter()
            .any(|frame| matches!(frame, FrameKind::SubscribeMetadata { .. })),
        "{inventory:?}"
    );
    answer_reads(&mut plane, &inventory);
    let _ = outbound(&mut plane);

    assert!(!plane.attach_session(AttachTarget::ByName("main".to_owned())));
    let (attach_id, _) = take_attach(&mut plane);
    plane.attached(attach_id, two_session_snapshot(false));
    let frames = outbound(&mut plane);
    let metadata: Vec<_> = frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::SubscribeMetadata {
                scope: phux_protocol::wire::frame::Scope::Resource(_),
                key,
            } => Some(("subscribe", key.as_str())),
            FrameKind::GetMetadata {
                scope: phux_protocol::wire::frame::Scope::Resource(_),
                key,
                ..
            } => Some(("read", key.as_str())),
            _ => None,
        })
        .collect();
    assert!(!metadata.is_empty(), "{frames:?}");
    assert!(
        metadata
            .iter()
            .all(|read| *read == ("read", phux_protocol::wire::frame::RESOURCE_ASKED_KEY)),
        "{metadata:?}"
    );
}
