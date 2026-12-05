//! How the palette moves: the highlight slides between rows, and the
//! panel's height eases as a query changes the rows, which land at once.

use rune::{Env, Key, Runtime};

use crate::desk::Desk;
use crate::keys::plain;
use crate::test_support::drive::run_frames;

fn palette(still: bool) -> Runtime<Desk> {
    let desk = crate::test_support::window();
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), Env::new(true, 2.0));
    rt.set_system_reduced_motion(still);
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    rt.update(|d, _| d.toggle_palette());
    for dt in [0.0, 1.0, 1.0] {
        rt.frame(dt);
    }
    rt
}

fn y(rt: &Runtime<Desk>, key: &str) -> f32 {
    rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0[1]
}

fn height(rt: &Runtime<Desk>, key: &str) -> f32 {
    rt.presented(key).unwrap_or_else(|| panic!("no {key}")).0[3]
}

fn between(v: f32, a: f32, b: f32) -> bool {
    v > a.min(b) + 0.5 && v < a.max(b) - 0.5
}

#[test]
fn the_highlight_slides_to_the_next_row_and_lands() {
    let mut rt = palette(false);
    let from = y(&rt, "palette-selection");
    assert_eq!(from, y(&rt, "palette-row-0"), "under the first row");
    let to = y(&rt, "palette-row-1");
    rt.key(plain(Key::Down));
    run_frames(&mut rt, 3);
    let mid = y(&rt, "palette-selection");
    assert!(between(mid, from, to), "mid-flight: {mid}, {from}..{to}");
    run_frames(&mut rt, 60);
    assert_eq!(
        y(&rt, "palette-selection"),
        to,
        "it lands under the picked row"
    );
}

/// Types a query that leaves no rows.
fn narrow(rt: &mut Runtime<Desk>) {
    for c in ["q", "x", "z"] {
        rt.key(plain(Key::Text(c.into())));
    }
}

#[test]
fn the_panel_eases_to_what_a_query_leaves_while_its_rows_land_at_once() {
    let mut rt = palette(false);
    let open = height(&rt, "palette");
    narrow(&mut rt);
    run_frames(&mut rt, 1);
    let results = height(&rt, "palette-results");
    run_frames(&mut rt, 2);
    let mid = height(&rt, "palette");
    run_frames(&mut rt, 60);
    let left = height(&rt, "palette");
    assert!(
        left < open - 1.0,
        "fewer rows, a shorter panel: {open} to {left}"
    );
    assert!(between(mid, open, left), "it eases: {open}, {mid}, {left}");
    assert_eq!(
        results,
        height(&rt, "palette-results"),
        "the rows landed in the frame they were typed"
    );
}

#[test]
fn under_reduce_motion_the_palette_lands_at_once() {
    let mut rt = palette(true);
    rt.key(plain(Key::Down));
    run_frames(&mut rt, 1);
    assert_eq!(y(&rt, "palette-selection"), y(&rt, "palette-row-1"));
    narrow(&mut rt);
    run_frames(&mut rt, 1);
    let left = height(&rt, "palette");
    run_frames(&mut rt, 30);
    assert_eq!(left, height(&rt, "palette"), "the panel lands at once");
}
