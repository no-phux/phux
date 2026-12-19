//! Browsing connections (`attach: None`, as Rune connects) promote their first
//! session selection into a connection-level `ATTACH` on the live socket so
//! the server counts them as attached clients and tracks their view state.

use super::*;

fn browsing_ready() -> ControlPlane {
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
    assert!(plane.input_ready(&terminal()));
}

#[test]
fn switching_sessions_before_promoted_attach_answers_keeps_the_newer_selection() {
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

    // ATTACHED for session 1 arrives: anchors attached_session without yanking
    // selected_session back from 2.
    plane.attached(attach_id, two_session_snapshot(false));
    let generation = u64::from(attach_id);
    empty_bootstrap(&mut plane, &terminal(), [generation, generation]);
    plane.feed(FrameKind::AttachReady { attach_id }).unwrap();

    assert_eq!(plane.attached_session(), Some(1));
    assert_eq!(plane.selected_session(), Some(2));
}

#[test]
fn refused_promoted_attach_keeps_browsing_alive_and_allows_attaching_another_session() {
    let mut plane = browsing_ready();

    assert!(!plane.attach_session(AttachTarget::ById(SessionId::new(1))));
    let _ = take_attach(&mut plane);

    plane
        .feed(FrameKind::Error {
            request_id: None,
            code: ErrorCode::SessionNotFound,
            message: "session disappeared".to_owned(),
        })
        .expect("browsing connection survives a stale session attach refusal");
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
