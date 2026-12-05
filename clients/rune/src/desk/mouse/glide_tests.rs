//! Trackpad scrolling through history follows the fingers point by point;
//! a mouse wheel steps whole rows.

use std::fmt::Write as _;

use rune::{Mods, Runtime};

use crate::desk::Desk;
use crate::test_support::drive::{TICK, settle};
use crate::test_support::terminal::Replica;

/// A terminal with two hundred lines of history, at its live tail.
fn scrolled() -> (Replica, Runtime<Desk>) {
    let mut replica = Replica::new(80, 24, 1);
    let lines = (1..=200).fold(String::new(), |mut lines, n| {
        let _ = write!(lines, "line {n}\r\n");
        lines
    });
    replica.feed(&lines);
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    let mut rt = crate::test_support::app(desk, (900.0, 600.0), 2.0);
    settle(&mut rt);
    (replica, rt)
}

/// Scroll by `rows` of a row, as a trackpad (`precise`) or a mouse wheel.
fn scroll(rt: &mut Runtime<Desk>, replica: &Replica, rows: f32, precise: bool) {
    let terminal = replica.terminal.clone();
    rt.update(move |d, _| {
        let dy = rows * d.metrics().cell_h;
        d.wheel_by(&terminal, (1.0, 1.0), dy, Mods::default(), precise);
    });
    rt.frame(TICK);
}

fn offset(rt: &Runtime<Desk>, replica: &Replica) -> u64 {
    rt.state.history_offset(&replica.terminal).expect("a view")
}

/// Where the grid is drawn, in rows from where it rests.
fn drawn(rt: &Runtime<Desk>, replica: &Replica, rest: f32) -> f32 {
    let grid = format!("grid-{}", replica.terminal);
    let top = rt.presented(&grid).expect("the grid").0[1];
    (rest - top) / rt.state.metrics().cell_h
}

/// The grid's own rect, and how far down the viewport's rows run in it.
fn viewport(rt: &Runtime<Desk>, replica: &Replica) -> ([f32; 4], f32) {
    let grid = rt
        .presented(&format!("grid-{}", replica.terminal))
        .expect("the grid")
        .0;
    let view = rt.state.view_of(&replica.terminal).expect("a view");
    let rows = replica.client.acquire_view(view).expect("a frame").rows;
    (grid, f32::from(rows) * rt.state.metrics().cell_h)
}

/// Whether the grid draws a row past the viewport's last: the fringe.
fn fringe(rt: &Runtime<Desk>, replica: &Replica) -> bool {
    let (grid, rows) = viewport(rt, replica);
    grid[3] > rows + 0.5
}

#[test]
fn a_trackpad_scrolls_history_point_by_point() {
    let (replica, mut rt) = scrolled();
    let tail = offset(&rt, &replica);
    let rest = rt
        .presented(&format!("grid-{}", replica.terminal))
        .expect("the grid")
        .0[1];
    // Three tenths of a row back: the row above comes in whole, drawn
    // seven tenths up, over the row the viewport no longer holds.
    scroll(&mut rt, &replica, 0.3, true);
    assert_eq!(offset(&rt, &replica), tail - 1);
    assert!((drawn(&rt, &replica, rest) - 0.7).abs() < 1e-3);
    assert!(fringe(&rt, &replica), "the row below shows under the last");
    // The rest of the row lands it whole.
    scroll(&mut rt, &replica, 0.7, true);
    assert_eq!(offset(&rt, &replica), tail - 1);
    assert!(drawn(&rt, &replica, rest).abs() < 1e-3);
    assert!(!fringe(&rt, &replica));
    // Half a row back toward the tail draws half a row on.
    scroll(&mut rt, &replica, -0.5, true);
    assert_eq!(offset(&rt, &replica), tail - 1);
    assert!((drawn(&rt, &replica, rest) - 0.5).abs() < 1e-3);
    // Past the tail it stops there: nothing below to draw.
    scroll(&mut rt, &replica, -0.6, true);
    assert_eq!(offset(&rt, &replica), tail);
    assert!(drawn(&rt, &replica, rest).abs() < 1e-3);
    assert_eq!(rt.state.glide(&replica.terminal), 0.0);
}

/// The row under the last is the one the viewport just gave up, drawn
/// from the replica's fringe.
#[test]
fn the_row_under_the_last_is_the_one_scrolled_out() {
    let (replica, mut rt) = scrolled();
    scroll(&mut rt, &replica, 3.0, false);
    let view = rt.state.view_of(&replica.terminal).expect("a view");
    let last = || {
        let frame = replica.client.acquire_view(view).expect("a frame");
        frame.row_text(frame.rows - 1)
    };
    let leaving = last();
    assert!(leaving.starts_with("line "), "{leaving:?}");
    let key = format!("/grid-{}/", replica.terminal);
    // The viewport's last row, as drawn: where, and which element.
    let bottom = |rt: &Runtime<Desk>| {
        (rt.elements().into_iter())
            .filter(|e| {
                e.path.contains(&key) && e.key.as_deref().is_some_and(|k| k.starts_with('r'))
            })
            .map(|e| (e.rect[1], e.path))
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("a row")
    };
    let (was, row) = bottom(&rt);
    scroll(&mut rt, &replica, 0.25, true);
    assert_ne!(last(), leaving, "the viewport gave it up");
    let (now, fringe) = bottom(&rt);
    assert_eq!(fringe, row, "the same row, not a copy");
    let cell = rt.state.metrics().cell_h;
    assert!(
        (now - was - 0.25 * cell).abs() < 1e-3,
        "moved with the fingers"
    );
    let (grid, rows) = viewport(&rt, &replica);
    let drawn: String = rt
        .elements()
        .into_iter()
        .filter(|e| e.path.contains(&key) && e.rect[1] >= grid[1] + rows - 0.5)
        .filter_map(|e| e.text)
        .collect();
    assert!(drawn.contains(leaving.trim()), "{drawn:?} has {leaving:?}");
}

#[test]
fn history_s_top_stops_a_glide_whole() {
    let (replica, mut rt) = scrolled();
    for _ in 0..3 {
        scroll(&mut rt, &replica, 90.0, true);
    }
    scroll(&mut rt, &replica, 0.3, true);
    assert_eq!(offset(&rt, &replica), 0, "at the top");
    assert_eq!(rt.state.glide(&replica.terminal), 0.0, "nothing above it");
}

#[test]
fn a_mouse_wheel_steps_whole_rows() {
    let (replica, mut rt) = scrolled();
    let tail = offset(&rt, &replica);
    scroll(&mut rt, &replica, 0.6, false);
    assert_eq!(offset(&rt, &replica), tail, "not a row yet");
    assert_eq!(rt.state.glide(&replica.terminal), 0.0);
    scroll(&mut rt, &replica, 0.6, false);
    assert_eq!(offset(&rt, &replica), tail - 1);
    assert_eq!(rt.state.glide(&replica.terminal), 0.0);
}

/// The part of a row belongs to the history row it was left at: typing
/// snaps to the tail, a key pages back, and the grid rests whole.
#[test]
fn a_glide_stays_with_the_row_it_was_left_at() {
    let (replica, mut rt) = scrolled();
    let rest = rt
        .presented(&format!("grid-{}", replica.terminal))
        .expect("the grid")
        .0[1];
    scroll(&mut rt, &replica, 3.0, false);
    scroll(&mut rt, &replica, 0.3, true);
    assert!((drawn(&rt, &replica, rest) - 0.7).abs() < 1e-3);
    let terminal = replica.terminal.clone();
    rt.update(move |d, _| d.follow_live(&terminal));
    rt.frame(TICK);
    rt.update(|d, _| d.scroll_page(-2));
    settle(&mut rt);
    assert_eq!(rt.state.glide(&replica.terminal), 0.0, "left behind");
    assert!(!fringe(&rt, &replica));
    assert!(drawn(&rt, &replica, rest).abs() < 1e-3);
    // The next stroke starts from a whole row.
    let paged = offset(&rt, &replica);
    scroll(&mut rt, &replica, 0.3, true);
    assert_eq!(offset(&rt, &replica), paged - 1);
    assert!((drawn(&rt, &replica, rest) - 0.7).abs() < 1e-3);
}
