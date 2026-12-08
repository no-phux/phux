//! The history rail: its thumb glides with a trackpad's part of a row,
//! widens under the pointer, scrubs history a part of a row at a time when
//! dragged and pages toward a press beside it.

use std::fmt::Write as _;

use rune::{Mods, Runtime};

use crate::desk::Desk;
use crate::test_support::drive::{TICK, settle};
use crate::test_support::terminal::Replica;

/// A terminal with two hundred lines of history, scrolled `back` rows into
/// it.
fn scrolled(back: f32) -> (Replica, Runtime<Desk>) {
    let mut replica = Replica::new(80, 24, 1);
    let lines = (1..=200).fold(String::new(), |mut lines, n| {
        let _ = write!(lines, "line {n}\r\n");
        lines
    });
    replica.feed(&lines);
    let mut desk = crate::test_support::window();
    desk.settings.smooth_scroll = false;
    replica.show(&mut desk);
    let mut rt = crate::test_support::app(desk, (900.0, 600.0), 2.0);
    settle(&mut rt);
    let terminal = replica.terminal.clone();
    rt.update(move |d, _| {
        let dy = back * d.metrics().cell_h;
        d.wheel_by(&terminal, (1.0, 1.0), dy, Mods::default(), false);
    });
    settle(&mut rt);
    (replica, rt)
}

fn thumb(rt: &Runtime<Desk>, replica: &Replica) -> [f32; 4] {
    rt.presented(&format!("rail-{}", replica.terminal))
        .expect("the thumb")
        .0
}

fn offset(rt: &Runtime<Desk>, replica: &Replica) -> u64 {
    rt.state.history_offset(&replica.terminal).expect("a view")
}

#[test]
fn the_thumb_glides_with_a_trackpads_part_of_a_row() {
    let (replica, mut rt) = scrolled(20.0);
    let whole = thumb(&rt, &replica)[1];
    let terminal = replica.terminal.clone();
    // Half a row back: the view takes the row above, drawn half a row on.
    rt.update(move |d, _| {
        let dy = 0.5 * d.metrics().cell_h;
        d.wheel_by(&terminal, (1.0, 1.0), dy, Mods::default(), true);
    });
    rt.frame(TICK);
    assert!((rt.state.glide(&replica.terminal) - 0.5).abs() < 1e-3);
    let half = thumb(&rt, &replica)[1];
    let terminal = replica.terminal.clone();
    rt.update(move |d, _| {
        let dy = 0.5 * d.metrics().cell_h;
        d.wheel_by(&terminal, (1.0, 1.0), dy, Mods::default(), true);
    });
    rt.frame(TICK);
    let row = thumb(&rt, &replica)[1];
    assert!(row < half && half < whole, "{whole} {half} {row}");
    assert!(
        ((whole - half) - (half - row)).abs() < 0.05,
        "half a row's travel: {whole} {half} {row}"
    );
}

#[test]
fn dragging_the_thumb_to_the_top_shows_history_s_first_row() {
    let (replica, mut rt) = scrolled(20.0);
    assert!(offset(&rt, &replica) > 0);
    let [x, y, w, h] = thumb(&rt, &replica);
    let (x, y) = (x + w / 2.0, y + h / 2.0);
    rt.pointer_move(x, y);
    rt.pointer_down(x, y);
    rt.frame(TICK);
    // A point of the thumb is a part of a row: the view glides with it.
    let at = |rt: &Runtime<Desk>| offset(rt, &replica) as f32 - rt.state.glide(&replica.terminal);
    let before = at(&rt);
    rt.pointer_move(x, y - 1.0);
    rt.frame(TICK);
    let moved = before - at(&rt);
    let part = (moved - moved.round()).abs();
    assert!(moved > 0.0 && part > 0.01, "{moved} rows for a point");
    for step in 1..=20_u8 {
        rt.pointer_move(x, y - 30.0 * f32::from(step));
        rt.frame(TICK);
    }
    rt.pointer_up(x, 0.0);
    settle(&mut rt);
    assert_eq!(offset(&rt, &replica), 0);
    assert_eq!(rt.state.glide(&replica.terminal), 0.0, "the top is whole");
}

#[test]
fn a_press_beside_the_thumb_pages_toward_it() {
    let (replica, mut rt) = scrolled(60.0);
    let before = offset(&rt, &replica);
    let hit = rt
        .presented(&format!("rail-hit-{}", replica.terminal))
        .expect("the rail")
        .0;
    let [_, y, _, _] = thumb(&rt, &replica);
    let x = hit[0] + hit[2] / 2.0;
    assert!(y - hit[1] > 20.0, "room above the thumb");
    rt.pointer_move(x, hit[1] + 4.0);
    rt.pointer_down(x, hit[1] + 4.0);
    rt.pointer_up(x, hit[1] + 4.0);
    settle(&mut rt);
    assert_eq!(before - offset(&rt, &replica), 23, "a page older");
}

#[test]
fn the_thumb_widens_under_the_pointer() {
    let (replica, mut rt) = scrolled(20.0);
    let rest = thumb(&rt, &replica)[2];
    let [x, y, w, h] = thumb(&rt, &replica);
    rt.pointer_move(x + w / 2.0, y + h / 2.0);
    settle(&mut rt);
    let wide = thumb(&rt, &replica)[2];
    assert!(wide > rest + 1.0, "{rest} → {wide}");
    rt.pointer_move(10.0, 10.0);
    settle(&mut rt);
    assert!((thumb(&rt, &replica)[2] - rest).abs() < 0.1);
}
