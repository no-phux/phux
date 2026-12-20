//! Keys sent on a connection that drops before the server confirms them
//! (a slow link's liveness probe gave up) go again once the link comes back
//! to the same server, exactly the ones the server says it never took, in
//! order, ahead of anything typed since. A restarted server gets none of
//! them, and the user is told.

use super::*;

const SERVER: [u8; 16] = [0xAB; 16];

fn hello_ok_typed(server: [u8; 16], token: u8, resumed: Option<u64>) -> FrameKind {
    let caps = phux_wire_fixtures::l3_caps()
        .with_typed_stream(Some([token; 16]))
        .with_typed_resumed(resumed);
    phux_wire_fixtures::HelloOk::new(server, caps).build()
}

/// A plane attached to `main` on a server that counts typed input.
fn typing_plane() -> Result<ControlPlane, String> {
    let options = ControlOptions {
        attach: Some(AttachTarget::ByName("main".to_owned())),
        viewport: (20, 4),
        ..ControlOptions::default()
    };
    let (mut plane, followups) = negotiate(options, hello_ok_typed(SERVER, 1, None), Some(2));
    let Some(&FrameKind::Attach { attach_id, .. }) = followups.get(1) else {
        return Err("second follow-up is ATTACH".to_owned());
    };
    attach(&mut plane, attach_id, b"ready");
    assert!(plane.input_ready(&terminal()));
    let _ = plane.take_outbound();
    Ok(plane)
}

fn typed(frames: &[FrameKind]) -> String {
    frames
        .iter()
        .filter_map(|frame| match frame {
            FrameKind::InputKey { event, .. } => event.text.clone(),
            _ => None,
        })
        .collect()
}

/// Drop the link and redial: the `HELLO` names the dropped connection.
fn redial(plane: &mut ControlPlane) -> Option<[u8; 16]> {
    plane.connection_lost(Some("liveness probe timed out".to_owned()));
    plane.connection_opened();
    outbound(plane).into_iter().find_map(|frame| match frame {
        FrameKind::Hello { client_caps, .. } => Some(client_caps.typed_resume),
        _ => None,
    })?
}

fn lost(plane: &mut ControlPlane) -> Vec<usize> {
    plane
        .take_events()
        .into_iter()
        .filter_map(|event| match event {
            Event::TypedInputLost(loss) => Some(loss.frames),
            _ => None,
        })
        .collect()
}

#[test]
fn keys_a_drop_lost_arrive_once_after_the_same_server_takes_the_link_back() -> Result<(), String> {
    let mut plane = typing_plane()?;
    assert!(plane.send_text(&terminal(), "ab"));
    assert_eq!(typed(&outbound(&mut plane)), "ab");

    assert_eq!(redial(&mut plane), Some([1; 16]));
    // The server took "a" before the link died, never "b".
    plane
        .feed(hello_ok_typed(SERVER, 2, Some(1)))
        .map_err(|error| error.to_string())?;
    // Typed while the pane is still coming back: it waits behind "b".
    assert!(plane.send_text(&terminal(), "c"));
    finish_reconnected_attach(&mut plane);
    assert!(plane.send_text(&terminal(), "d"));

    assert_eq!(typed(&outbound(&mut plane)), "bcd");
    assert_eq!(lost(&mut plane), Vec::<usize>::new());
    assert_eq!(typed(&outbound(&mut plane)), "", "resent exactly once");
    Ok(())
}

#[test]
fn a_second_drop_keeps_the_retried_prefix_ahead_of_the_waiting_tail() -> Result<(), String> {
    let mut plane = typing_plane()?;
    let other = ResourceId::local(8);
    assert!(plane.send_text(&terminal(), "ab"));
    assert!(plane.send_text(&other, "c"));
    assert!(plane.send_text(&terminal(), "d"));
    assert_eq!(typed(&outbound(&mut plane)), "abcd");

    // Only the first terminal returns. The other one holds up "cd".
    // Reinsert the unconfirmed prefix in order, even after a partial receipt.
    for (token, received, expected) in [(1, 0, "ab"), (2, 0, "ab"), (3, 1, "b")] {
        assert_eq!(redial(&mut plane), Some([token; 16]));
        plane
            .feed(hello_ok_typed(SERVER, token + 1, Some(received)))
            .map_err(|error| error.to_string())?;
        finish_reconnected_attach(&mut plane);
        assert_eq!(typed(&outbound(&mut plane)), expected);
        assert!(typed(&outbound(&mut plane)).is_empty());
        assert!(lost(&mut plane).is_empty());
    }
    Ok(())
}

#[test]
fn new_keys_follow_the_waiting_tail_even_after_a_prefix_retries() -> Result<(), String> {
    let mut plane = typing_plane()?;
    assert!(plane.send_text(&terminal(), "a"));
    assert!(plane.send_text(&ResourceId::local(8), "b"));
    assert!(plane.send_text(&terminal(), "c"));
    assert_eq!(typed(&outbound(&mut plane)), "abc");
    assert_eq!(redial(&mut plane), Some([1; 16]));
    plane
        .feed(hello_ok_typed(SERVER, 2, Some(0)))
        .map_err(|e| e.to_string())?;
    let start = plane.observed_time();
    finish_reconnected_attach(&mut plane);
    assert_eq!(typed(&outbound(&mut plane)), "a");

    plane.observe_time(start + std::time::Duration::from_secs(9));
    assert_eq!(redial(&mut plane), Some([2; 16]));
    plane
        .feed(hello_ok_typed(SERVER, 3, Some(0)))
        .map_err(|e| e.to_string())?;
    // "a" has a fresh wait. "d" follows "c", which is still behind "b".
    assert!(plane.send_text(&terminal(), "d"));
    plane.observe_time(start + std::time::Duration::from_secs(10));
    finish_reconnected_attach(&mut plane);
    assert_eq!(typed(&outbound(&mut plane)), "a");
    assert_eq!(lost(&mut plane), vec![3]);
    assert!(typed(&outbound(&mut plane)).is_empty());
    Ok(())
}

#[test]
fn embedded_drain_expires_waiting_keys_and_wakes_the_listener() -> Result<(), String> {
    check_late_drain(ExpiryTrigger::Drain)?;
    check_late_drain(ExpiryTrigger::DrainWithSuffix)?;
    check_late_drain(ExpiryTrigger::NewKey)
}

#[derive(Clone, Copy)]
enum ExpiryTrigger {
    Drain,
    DrainWithSuffix,
    NewKey,
}

fn ready_before_deadline() -> Result<ControlPlane, String> {
    use std::time::{Duration, Instant};

    // Ready at 9,999 ms, but the embedder drains after 10 s without
    // another inbound frame to advance the control plane's clock.
    let start = Instant::now()
        .checked_sub(Duration::from_secs(11))
        .ok_or("cannot backdate the fixture")?;
    let options = ControlOptions {
        attach: Some(AttachTarget::ByName("main".to_owned())),
        viewport: (20, 4),
        ..ControlOptions::default()
    };
    let mut plane = ControlPlane::new(start, options);
    plane.connection_opened();
    let _ = plane.take_outbound();
    plane
        .feed(hello_ok_typed(SERVER, 1, None))
        .map_err(|error| error.to_string())?;
    finish_reconnected_attach(&mut plane);
    assert!(plane.send_text(&terminal(), "a"));
    assert_eq!(typed(&outbound(&mut plane)), "a");
    assert_eq!(redial(&mut plane), Some([1; 16]));
    plane
        .feed(hello_ok_typed(SERVER, 2, Some(0)))
        .map_err(|error| error.to_string())?;
    plane.observe_time(start + Duration::from_millis(9_999));
    finish_reconnected_attach(&mut plane);
    assert!(plane.input_ready(&terminal()));
    Ok(plane)
}

fn check_late_drain(trigger: ExpiryTrigger) -> Result<(), String> {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use phux_client_runtime::runtime::{Listener, Runtime};

    struct Wakes(AtomicUsize);
    impl Listener for Wakes {
        fn on_activity(&self) {
            self.0.fetch_add(1, Ordering::Relaxed);
        }
    }

    let mut plane = ready_before_deadline()?;
    let with_suffix = matches!(trigger, ExpiryTrigger::DrainWithSuffix);
    if with_suffix {
        assert!(plane.send_text(&terminal(), "b"));
    }

    let client = Runtime::embedded(ControlOptions::default());
    client.with_control(|control| *control = plane);
    let wakes = Arc::new(Wakes(AtomicUsize::new(0)));
    client.set_listener(wakes.clone());
    let _ = client.take_events();
    if with_suffix {
        let _ = client.organization();
        assert_eq!(wakes.0.load(Ordering::Relaxed), 1);
        assert!(client.take_events().is_empty());
    }
    let expected_text = if matches!(trigger, ExpiryTrigger::NewKey) {
        assert!(client.with_control(|plane| plane.send_text(&terminal(), "c")));
        // No timer, inbound frame or outbound drain has run yet.
        assert_eq!(wakes.0.load(Ordering::Relaxed), 2);
        "c"
    } else {
        ""
    };
    let sent: Vec<_> = client
        .take_outbound()
        .iter()
        .map(|frame| decode(frame))
        .collect();
    assert_eq!(typed(&sent), expected_text);
    assert_eq!(wakes.0.load(Ordering::Relaxed), 2);
    let expected = 1 + usize::from(with_suffix);
    assert!(
        matches!(client.take_events().as_slice(), [Event::TypedInputLost(loss)] if loss.frames == expected)
    );
    assert!(client.take_outbound().is_empty());
    assert_eq!(wakes.0.load(Ordering::Relaxed), 2);
    Ok(())
}

#[test]
fn a_ready_pane_cannot_replay_expired_keys_before_the_timer_runs() -> Result<(), String> {
    for (millis, expected, losses) in [(9_999, "ab", vec![]), (10_000, "", vec![2])] {
        let mut plane = typing_plane()?;
        assert!(plane.send_text(&terminal(), "ab"));
        assert_eq!(typed(&outbound(&mut plane)), "ab");
        assert_eq!(redial(&mut plane), Some([1; 16]));
        plane
            .feed(hello_ok_typed(SERVER, 2, Some(0)))
            .map_err(|error| error.to_string())?;
        let resumed = plane.observed_time();
        finish_reconnected_attach(&mut plane);
        plane.observe_time(resumed + std::time::Duration::from_millis(millis));
        assert_eq!(typed(&outbound(&mut plane)), expected);
        assert_eq!(lost(&mut plane), losses);
        assert!(typed(&outbound(&mut plane)).is_empty());
        assert!(lost(&mut plane).is_empty());
    }
    Ok(())
}

#[test]
fn a_restarted_server_gets_none_of_them_and_the_user_is_told() -> Result<(), String> {
    let mut plane = typing_plane()?;
    assert!(plane.send_text(&terminal(), "ab"));
    let _ = plane.take_outbound();

    assert_eq!(redial(&mut plane), Some([1; 16]));
    // A new incarnation never issued the token, so it reports no count.
    // This plane can't reattach `main` on it unchecked, so it refuses.
    let refused = plane.feed(hello_ok_typed([0xCD; 16], 2, None));
    assert!(matches!(refused, Err(ControlError::Refused(_))));

    assert_eq!(typed(&outbound(&mut plane)), "");
    assert_eq!(lost(&mut plane), vec![2]);
    Ok(())
}
