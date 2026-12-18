//! The folded sidebar's hover peek in a live window: a pointer resting on
//! the leading edge brings the sidebar out over the panes, and it goes
//! when the pointer leaves it.

use super::tests::listed;
use crate::test_support::drive::{poll_at, settle};

fn host_width(rt: &rune::Runtime<crate::desk::Desk>) -> f32 {
    rt.presented("sidebar-host")
        .map_or(0.0, |([_, _, w, _], _)| w)
}

#[test]
fn a_pointer_resting_on_the_edge_peeks_the_folded_sidebar_until_it_leaves() {
    let mut rt = listed(true);
    settle(&mut rt);
    rt.update(|d, _| d.set_sidebar_open(false));
    settle(&mut rt);
    assert!(host_width(&rt) < 0.5, "folded away");
    let (x, y) = rt.find("sidebar-peek-edge").expect("the edge listens");

    // Passing through opens nothing.
    rt.pointer_move(x, y);
    rt.pointer_move(x + 400.0, y);
    settle(&mut rt);
    assert!(!rt.state.sidebar_shown(), "a pass is no rest");

    // The window's poll runs the rest's clock.
    poll_at(&mut rt, 10.0);
    rt.pointer_move(x, y);
    poll_at(&mut rt, 10.05);
    assert!(!rt.state.sidebar_shown(), "not before the rest is up");
    poll_at(&mut rt, 10.2);
    settle(&mut rt);
    assert!(rt.state.sidebar_floats(), "the rest brings it out");
    assert!(
        !rt.state.sidebar_docked(),
        "over the panes, not beside them"
    );
    let wide = host_width(&rt);
    assert!(wide > 100.0, "out at its width: {wide}");

    // Onto the sidebar's own rows it stays.
    rt.pointer_move(wide / 2.0, y);
    settle(&mut rt);
    assert!(rt.state.sidebar_floats(), "it holds under the pointer");

    rt.pointer_move(wide + 200.0, y);
    settle(&mut rt);
    assert!(!rt.state.sidebar_shown(), "and goes when the pointer does");
    assert!(!rt.state.sidebar_open, "the preference is untouched");
}

#[test]
fn the_edge_does_not_listen_once_the_peek_is_switched_off() {
    let mut rt = listed(true);
    settle(&mut rt);
    rt.update(|d, _| {
        d.set_sidebar_open(false);
        d.toggle_hover_peek();
    });
    settle(&mut rt);
    assert!(!rt.state.sidebar_peek_edge(), "switched off");
    let y = rt.viewport().1 / 2.0;
    poll_at(&mut rt, 10.0);
    rt.pointer_move(1.0, y);
    poll_at(&mut rt, 10.5);
    settle(&mut rt);
    assert!(
        !rt.state.sidebar_shown(),
        "a rest on the edge opens nothing"
    );
}
