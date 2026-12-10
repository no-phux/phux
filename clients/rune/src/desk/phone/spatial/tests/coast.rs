//! A scroll thrown through the native host's own touches: its speed is
//! timed by their stamps, and its coast keeps the host's display link
//! running until it is spent.

use super::*;
use rune::Runtime;
use rune::TouchPhase::{Ended, Moved, Started};

fn tick(rt: &mut Runtime<Desk>, clock: f64) {
    rt.update(|d, tx| {
        d.poll(clock, tx);
    });
    rt.frame(1.0 / 60.0);
}

/// A point a few cells into the focused terminal's grid.
fn in_grid(rt: &Runtime<Desk>) -> (f32, f32) {
    let [x, y] = rt.state.connection.origins[&id(1)];
    (x + 30.0, y + 60.0)
}

fn coasting(rt: &Runtime<Desk>) -> bool {
    rt.state.phone.as_ref().unwrap().fling.is_some()
}

/// One host touch at `seconds` on the host's clock, then a frame.
fn host(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, (x, y): (f32, f32), seconds: f64) {
    crate::mobile::touch(rt, 1, phase, x, y, seconds);
    rt.frame(1.0 / 60.0);
}

#[test]
fn a_host_timed_coast_keeps_the_display_link_running_until_it_stops() {
    let (client, mut rt) = fixture(true);
    let (x, y) = in_grid(&rt);
    assert!(!crate::mobile::wants_frames(&rt), "at rest the link sleeps");
    // The host's clock is the device's uptime, nothing like the app's: a
    // speed timed across the two would be nonsense.
    let stamp = 9_000.0;
    host(&mut rt, Started, (x, y), stamp);
    for k in 1..=6 {
        // 1250 pt/s, one host touch every 8 ms, while frames run late.
        let at = (x, y + 10.0 * f32::from(u8::try_from(k).unwrap()));
        host(&mut rt, Moved, at, stamp + 0.008 * f64::from(k));
        tick(&mut rt, 1.0 + 0.03 * f64::from(k));
    }
    assert!(
        crate::mobile::wants_frames(&rt),
        "a scrolling finger steps on every vsync"
    );
    host(&mut rt, Ended, (x, y + 60.0), stamp + 0.056);
    assert!(coasting(&rt), "a quick lift coasts");
    assert!(crate::mobile::wants_frames(&rt), "so does its coast");
    let mut clock = 1.2;
    while coasting(&rt) && clock < 8.0 {
        clock += 1.0 / 120.0;
        tick(&mut rt, clock);
        assert_eq!(crate::mobile::wants_frames(&rt), coasting(&rt));
    }
    assert!(!coasting(&rt), "friction or the top of history ends it");
    assert!(!crate::mobile::wants_frames(&rt), "then the link sleeps");
    no_input(&client);
}

/// A trackpad's scroll over the terminal, through the host: back through
/// history and home again, with nothing typed.
#[test]
fn a_hosts_trackpad_scroll_moves_through_history() {
    use rune::GesturePhase::{Began, Ended, Moved};

    let (client, mut rt) = fixture(true);
    let at = in_grid(&rt).into();
    let live = rt.state.history_offset(&id(1));
    let mut scroll = |phase, dy| {
        crate::mobile::scroll(&mut rt, phase, [0.0, dy], at);
        rt.frame(1.0 / 60.0);
        rt.state.history_offset(&id(1))
    };
    scroll(Began, 20.0);
    let back = scroll(Moved, 60.0);
    assert_ne!(back, live, "older rows");
    scroll(Moved, -400.0);
    assert_eq!(scroll(Ended, 0.0), live, "and home");
    no_input(&client);
}
