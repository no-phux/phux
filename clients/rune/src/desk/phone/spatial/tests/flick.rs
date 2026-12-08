//! A swipe toward a split hands the finger's speed on: the committed
//! canvas carries on at it into the next pane rather than starting again
//! from rest, even though the focus change resets the swipe.

use super::*;
use rune::Runtime;
use rune::TouchPhase::{Ended, Moved, Started};

fn host(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, (x, y): (f32, f32), seconds: f64) {
    crate::mobile::touch(rt, 1, phase, x, y, seconds);
    rt.frame(1.0 / 120.0);
}

/// A finger swipes 120 pt toward the right-hand split and lifts there:
/// thrown in 50 ms, or dragged slowly and held still before lifting. The
/// canvas's left edge a few frames after the commit.
fn canvas_after(thrown: bool) -> f32 {
    let (client, mut rt) = fixture(true);
    let (x, y) = swipe_origin(&rt, false);
    let stamp = 40.0;
    host(&mut rt, Started, (x, y), stamp);
    let step = if thrown { 0.01 } else { 0.08 };
    for k in 1..=5_u8 {
        let at = (x - 24.0 * f32::from(k), y);
        host(&mut rt, Moved, at, stamp + step * f64::from(k));
    }
    let mut lift = stamp + step * 5.0;
    if !thrown {
        for _ in 0..4 {
            lift += 0.08;
            host(&mut rt, Moved, (x - 120.0, y), lift);
        }
    }
    host(&mut rt, Ended, (x - 120.0, y), lift + 0.004);
    assert_eq!(focus(&rt), id(3), "the swipe committed");
    assert_eq!(rt.state.phone.as_ref().unwrap().travel, [0.0; 2]);
    for _ in 0..3 {
        rt.frame(1.0 / 120.0);
    }
    let edge = geometry(&rt, "phone-canvas").rect[0];
    settle_springs(&mut rt);
    no_input(&client);
    edge
}

#[test]
fn a_committed_flick_carries_the_canvas_on_at_the_fingers_speed() {
    let thrown = canvas_after(true);
    let held = canvas_after(false);
    assert!(
        thrown < held - 4.0,
        "a thrown canvas runs on toward the next pane ({thrown}) ahead of \
         one let go from rest ({held})"
    );
}
