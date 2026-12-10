//! A resize retires the terminal's published generation and the server
//! sends its replacement. Input in that gap waits for the replacement on
//! the live attach: it is not refused as if the link were down. A phone's
//! keyboard rising resizes the grid just as the user starts typing.

use super::*;

fn resize_tombstone(plane: &mut ControlPlane) {
    plane
        .feed(FrameKind::BootstrapTombstone {
            terminal_id: terminal(),
            stream_id: StreamId::new(1).unwrap(),
            bootstrap_id: BootstrapId::new(1).unwrap(),
            reason: phux_protocol::wire::frame::TombstoneReason::Resize,
            last_valid_seq: 0,
        })
        .expect("TOMBSTONE");
}

fn refused_for_readiness(plane: &mut ControlPlane) -> bool {
    plane.take_events().iter().any(|event| {
        matches!(
            event,
            Event::InputDelivery { outcome: DeliveryOutcome::Refused, message, .. }
                if message.contains("not ready")
        )
    })
}

#[cfg(feature = "engine")]
#[test]
fn input_during_a_resize_replacement_waits_rather_than_refusing() {
    let (mut plane, attach_id) = negotiated();
    attach(&mut plane, attach_id, b"ready");
    assert!(plane.input_ready(&terminal()));
    assert!(
        !plane.input_waits(&terminal()),
        "ready input has nothing to wait for"
    );

    resize_tombstone(&mut plane);
    assert!(
        !plane.input_ready(&terminal()),
        "the retired generation takes no raw input"
    );
    assert!(
        plane.input_waits(&terminal()),
        "the replacement is coming on this attach"
    );
    let _ = plane.take_events();
    let _ = plane.apply_composed_line(&terminal(), "echo hi");
    assert!(
        !refused_for_readiness(&mut plane),
        "a composed line is not refused while its terminal swaps generations"
    );

    empty_bootstrap(&mut plane, &terminal(), [1, 2]);
    assert!(
        plane.input_ready(&terminal()),
        "the replacement takes input"
    );
    assert!(!plane.input_waits(&terminal()));
}

#[cfg(feature = "engine")]
#[test]
fn an_ended_attach_is_no_wait() {
    let (mut plane, attach_id) = negotiated();
    attach(&mut plane, attach_id, b"ready");
    resize_tombstone(&mut plane);
    plane
        .feed(FrameKind::Detached {
            reason: Some(DetachReason::AuthorizationRevoked),
            message: String::new(),
        })
        .expect("a non-fatal ending");
    assert!(!plane.input_waits(&terminal()));
    let _ = plane.take_events();
    let _ = plane.apply_composed_line(&terminal(), "echo hi");
    assert!(
        refused_for_readiness(&mut plane),
        "an ended attach still refuses out loud"
    );
}

#[test]
fn a_terminal_never_attached_is_no_wait() {
    let (plane, _) = negotiated();
    assert!(!plane.input_ready(&terminal()));
    assert!(!plane.input_waits(&terminal()));
}
