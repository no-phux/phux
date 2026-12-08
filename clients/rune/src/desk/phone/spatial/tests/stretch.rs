//! Scrollback's top gives like a rubber band under a phone's finger, and
//! a coast arriving there bounces, through the native host's own touches.

use super::*;
use rune::Runtime;
use rune::TouchPhase::{Ended, Moved, Started};

/// A point a few cells into the focused terminal's grid.
fn in_grid(rt: &Runtime<Desk>) -> (f32, f32) {
    let [x, y] = rt.state.connection.origins[&id(1)];
    (x + 30.0, y + 60.0)
}

/// The fixture's terminal follows its live tail: scroll it to the top of
/// its history, as a wheel does.
fn to_top(rt: &mut Runtime<Desk>) {
    let (x, y) = in_grid(rt);
    rt.update(|d, _| d.wheel(&id(1), x, y, 100_000.0, rune::Mods::default()));
    rt.frame(1.0 / 120.0);
}

/// Where the focused terminal's grid is drawn, down the screen.
fn grid_y(rt: &Runtime<Desk>) -> f32 {
    crate::ui::element(rt, "grid-@1").rect[1]
}

fn host(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, (x, y): (f32, f32), seconds: f64) {
    crate::mobile::touch(rt, 1, phase, x, y, seconds);
    rt.frame(1.0 / 120.0);
}

fn settle(rt: &mut Runtime<Desk>, clock: &mut f64) -> f32 {
    let mut furthest = grid_y(rt);
    for _ in 0..180 {
        *clock += 1.0 / 120.0;
        let at = *clock;
        rt.update(|d, tx| {
            d.poll(at, tx);
        });
        rt.frame(1.0 / 120.0);
        furthest = furthest.max(grid_y(rt));
    }
    furthest
}

#[test]
fn a_finger_past_history_top_stretches_the_grid_and_a_lift_springs_it_back() {
    let (client, mut rt) = fixture(true);
    assert!(
        !rt.state.at_history_top(&id(1)),
        "the fixture follows its tail"
    );
    to_top(&mut rt);
    assert!(rt.state.at_history_top(&id(1)), "the fixture shows its top");
    let rest = grid_y(&rt);
    let (x, y) = in_grid(&rt);
    host(&mut rt, Started, (x, y), 1.0);
    for k in 1..=20_u8 {
        let at = (x, y + 10.0 * f32::from(k));
        host(&mut rt, Moved, at, 1.0 + 0.016 * f64::from(k));
    }
    rt.frame(1.0 / 120.0);
    let stretched = grid_y(&rt) - rest;
    assert!(
        stretched > 20.0 && stretched < 150.0,
        "{stretched}: follows the finger's 200 pt, giving less the further it goes"
    );
    // Slowly back up: the stretch gives way first.
    host(&mut rt, Moved, (x, y + 150.0), 1.5);
    rt.frame(1.0 / 120.0);
    assert!(
        grid_y(&rt) - rest < stretched,
        "eases as the finger returns"
    );
    host(&mut rt, Ended, (x, y + 150.0), 2.2);
    let mut clock = 2.2;
    settle(&mut rt, &mut clock);
    assert!(
        (grid_y(&rt) - rest).abs() < 0.5,
        "{} springs back to {rest}",
        grid_y(&rt)
    );
    assert!(
        rt.state.phone.as_ref().unwrap().fling.is_none(),
        "a let-go stretch does not coast"
    );
    no_input(&client);
}

#[test]
fn a_coast_into_history_top_bounces_there() {
    let (client, mut rt) = fixture(true);
    to_top(&mut rt);
    let rest = grid_y(&rt);
    let (x, y) = in_grid(&rt);
    // A quick throw toward older rows lifts before any stretch: it coasts
    // straight into the top.
    host(&mut rt, Started, (x, y), 5.0);
    host(&mut rt, Moved, (x, y + 4.0), 5.004);
    host(&mut rt, Ended, (x, y + 12.0), 5.012);
    let mut clock = 5.1;
    let furthest = settle(&mut rt, &mut clock) - rest;
    assert!(
        furthest > 1.0,
        "{furthest}: the grid carries on past the top"
    );
    assert!((grid_y(&rt) - rest).abs() < 0.5, "and springs back");
    no_input(&client);
}
