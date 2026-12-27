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
