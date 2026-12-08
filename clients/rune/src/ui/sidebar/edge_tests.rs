//! The sidebar's edge in a live window: the rail's trailing edge stays
//! under the pointer as it drags, the width is kept on release, and a
//! double click springs it back to the window's width.

use rune::Runtime;

use super::tests::listed;
use crate::desk::Desk;
use crate::test_support::drive::{run_frames, settle};

fn right(rt: &Runtime<Desk>, key: &str) -> f32 {
    let ([x, _, w, _], _) = rt
        .presented(key)
        .unwrap_or_else(|| panic!("{key} is drawn"));
    x + w
}

fn grip(rt: &Runtime<Desk>) -> (f32, f32) {
    rt.find("sidebar-edge").expect("the docked sidebar's edge")
}

#[test]
fn the_rails_edge_rides_the_pointer_and_a_double_click_resets_it() {
    let mut rt = listed(true);
    settle(&mut rt);
    let start = right(&rt, "sidebar-host");
    let (x, y) = grip(&rt);
    assert!(
        (x - start).abs() < 0.5,
        "the grip sits on the edge: {x} {start}"
    );
    rt.pointer_down(x, y);
    for dx in [10.0, 40.0, 75.0] {
        rt.pointer_move(x + dx, y);
        run_frames(&mut rt, 1);
        let edge = right(&rt, "sidebar-host");
        assert!(
            (edge - (start + dx)).abs() < 0.5,
            "under the pointer each frame: {edge} for {dx}"
        );
        assert!((grip(&rt).0 - edge).abs() < 0.5, "the grip rides it");
    }
    rt.pointer_up(x + 75.0, y);
    settle(&mut rt);
    assert_eq!(rt.state.settings.sidebar_width, Some(start + 75.0));
    assert!((right(&rt, "sidebar-host") - (start + 75.0)).abs() < 0.5);
    let (x, y) = grip(&rt);
    for _ in 0..2 {
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
    }
    run_frames(&mut rt, 3);
    let springing = right(&rt, "sidebar-host");
    assert!(
        springing > start + 0.5 && springing < start + 74.5,
        "it springs back, not snaps: {springing}"
    );
    settle(&mut rt);
    assert_eq!(rt.state.settings.sidebar_width, None, "the window's again");
    assert!((right(&rt, "sidebar-host") - start).abs() < 0.5);
}

#[test]
fn the_arrows_step_the_focused_edge() {
    let mut rt = listed(true);
    settle(&mut rt);
    let start = rt.state.sidebar_width();
    rt.update(|_, tx| tx.focus("sidebar-edge", true));
    for key in [rune::Key::Right, rune::Key::Right, rune::Key::Left] {
        rt.key(rune::KeyEvent {
            key,
            mods: rune::Mods::default(),
        });
        run_frames(&mut rt, 1);
    }
    assert_eq!(
        rt.state.settings.sidebar_width,
        Some(start + 8.0),
        "two steps wider, one back"
    );
}
