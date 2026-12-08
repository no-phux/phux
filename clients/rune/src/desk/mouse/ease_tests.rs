//! A mouse wheel's notches and the page keys ease through history: the
//! drawn position moves a part of a row a frame, never back, and lands
//! exactly where the rows asked for put it.

use std::fmt::Write as _;

use rune::{Mods, Runtime};

use crate::desk::Desk;
use crate::test_support::drive::{TICK, settle};
use crate::test_support::terminal::Replica;

/// A terminal with two hundred lines of history, at its live tail.
fn scrolled(reduced: bool) -> (Replica, Runtime<Desk>) {
    let mut replica = Replica::new(80, 24, 1);
    let lines = (1..=200).fold(String::new(), |mut lines, n| {
        let _ = write!(lines, "line {n}\r\n");
        lines
    });
    replica.feed(&lines);
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    let mut rt = crate::test_support::app(desk, (900.0, 600.0), 2.0);
    rt.set_system_reduced_motion(reduced);
    settle(&mut rt);
    rt.update(|d, _| d.set_clock(10.0));
    (replica, rt)
}

/// Where the view is, in rows of history: its first row and the part of a
/// row drawn past it.
fn position(rt: &Runtime<Desk>, replica: &Replica) -> f32 {
    let offset = rt.state.history_offset(&replica.terminal).expect("a view");
    offset as f32 + rt.state.glide(&replica.terminal)
}

/// A wheel's notch of `rows` rows, older positive.
fn notch(rt: &mut Runtime<Desk>, replica: &Replica, rows: f32) {
    let terminal = replica.terminal.clone();
    rt.update(move |d, tx| {
        let dy = rows * d.metrics().cell_h;
        d.wheel_notch(&terminal, (1.0, 1.0), dy, Mods::default());
        d.wake_ease(tx);
    });
    rt.frame(TICK);
}

/// One frame at 120 Hz, polled as the window polls: the travel's share.
fn tick(rt: &mut Runtime<Desk>) {
    rt.update(|d, tx| {
        let clock = d.clock + 1.0 / 120.0;
        d.set_clock(clock);
        d.tick_wheel(tx);
    });
    rt.frame(1.0 / 120.0);
}

/// Poll until the travel ends; each frame's position.
fn travel(rt: &mut Runtime<Desk>, replica: &Replica) -> Vec<f32> {
    let mut seen = vec![position(rt, replica)];
    for _ in 0..120 {
        if !rt.state.easing() {
            break;
        }
        tick(rt);
        seen.push(position(rt, replica));
    }
    seen
}

#[test]
fn a_notch_glides_three_rows_in_under_a_fifth_of_a_second() {
    let (replica, mut rt) = scrolled(false);
    let tail = position(&rt, &replica);
    notch(&mut rt, &replica, 3.0);
    assert!(
        (position(&rt, &replica) - tail).abs() < 1e-3,
        "the notch itself moves nothing yet"
    );
    let seen = travel(&mut rt, &replica);
    let frames = seen.len() - 1;
    assert!(frames as f64 / 120.0 <= 0.2, "{frames} frames");
    assert!(frames > 4, "eased, not landed: {seen:?}");
    for pair in seen.windows(2) {
        let step = pair[0] - pair[1];
        assert!(step >= -1e-4, "never back: {seen:?}");
        assert!(step <= 1.0, "under a row a frame: {seen:?}");
    }
    assert!(
        (position(&rt, &replica) - (tail - 3.0)).abs() < 1e-3,
        "{seen:?}"
    );
    assert_eq!(rt.state.glide(&replica.terminal), 0.0, "rests whole");
}

#[test]
fn notches_add_up_and_come_back_down_to_the_tail() {
    let (replica, mut rt) = scrolled(false);
    let tail = position(&rt, &replica);
    for _ in 0..4 {
        notch(&mut rt, &replica, 3.0);
        tick(&mut rt);
    }
    travel(&mut rt, &replica);
    assert!((position(&rt, &replica) - (tail - 12.0)).abs() < 1e-3);
    for _ in 0..6 {
        notch(&mut rt, &replica, -3.0);
        tick(&mut rt);
    }
    travel(&mut rt, &replica);
    assert!(
        (position(&rt, &replica) - tail).abs() < 1e-3,
        "stops at the tail"
    );
    assert!(!rt.state.easing());
}

#[test]
fn reduce_motion_and_the_setting_land_whole_rows_at_once() {
    for reduced in [true, false] {
        let (replica, mut rt) = scrolled(reduced);
        if !reduced {
            rt.update(|d, _| d.toggle_smooth_scroll());
        }
        let tail = position(&rt, &replica);
        notch(&mut rt, &replica, 3.0);
        assert!((position(&rt, &replica) - (tail - 3.0)).abs() < 1e-3);
        assert!(!rt.state.easing(), "nothing to ease");
    }
}

#[test]
fn page_up_glides_a_page_and_page_down_brings_it_back() {
    let (replica, mut rt) = scrolled(false);
    let tail = position(&rt, &replica);
    let page = -rt.state.page_rows(-2) as f32;
    rt.update(|d, tx| d.page(-2, tx));
    let seen = travel(&mut rt, &replica);
    assert!(seen.len() > 4, "eased: {seen:?}");
    assert!((position(&rt, &replica) - (tail - page)).abs() < 1e-3);
    rt.update(|d, tx| d.page(2, tx));
    travel(&mut rt, &replica);
    assert!((position(&rt, &replica) - tail).abs() < 1e-3);
}

#[test]
fn another_path_moving_the_view_ends_the_travel() {
    let (replica, mut rt) = scrolled(false);
    let tail = position(&rt, &replica);
    notch(&mut rt, &replica, 9.0);
    tick(&mut rt);
    tick(&mut rt);
    let terminal = replica.terminal.clone();
    rt.update(move |d, _| d.follow_live(&terminal));
    tick(&mut rt);
    assert!(!rt.state.easing());
    assert!(
        (position(&rt, &replica) - tail).abs() < 1e-3,
        "left at the tail"
    );
}

#[test]
fn history_s_top_stops_the_travel() {
    let (replica, mut rt) = scrolled(false);
    notch(&mut rt, &replica, 400.0);
    travel(&mut rt, &replica);
    assert_eq!(position(&rt, &replica), 0.0);
    assert!(!rt.state.easing());
}
