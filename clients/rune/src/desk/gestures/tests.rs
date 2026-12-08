//! A pinch zooms past its threshold and only then, once a gesture; a
//! sideways swipe moves the sidebar only from its edge.

use phux_protocol::ids::ResourceId;
use rune::{GesturePhase, MagnifyEvent, Runtime, WheelEvent};

use crate::desk::Desk;
use crate::test_support::drive::settle;

fn window() -> (ResourceId, Runtime<Desk>) {
    let (_client, mut rt) = crate::test_support::input_fixture();
    settle(&mut rt);
    let pane = rt.state.shown_resource().expect("a pane").clone();
    (pane, rt)
}

/// A pinch over `pane`: fingers down, `deltas` spread, fingers up.
fn pinch(desk: &mut Desk, pane: &ResourceId, deltas: &[f32]) -> Vec<Option<(f32, bool)>> {
    let mut seen = Vec::new();
    desk.magnify(pane, MagnifyEvent::new(0.0).phase(GesturePhase::Began));
    for delta in deltas {
        assert!(desk.magnify(pane, MagnifyEvent::new(*delta).phase(GesturePhase::Moved)));
        seen.push(desk.pinch(pane));
    }
    desk.magnify(pane, MagnifyEvent::new(0.0).phase(GesturePhase::Ended));
    seen
}

#[test]
fn a_small_pinch_follows_the_fingers_and_zooms_nothing() {
    let (pane, mut rt) = window();
    let seen = pinch(&mut rt.state, &pane, &[0.05, 0.05]);
    assert_eq!(rt.state.connection.zoomed, None);
    let scales: Vec<f32> = seen.iter().map(|s| s.expect("pinched").0).collect();
    assert!(scales[0] > 1.0 && scales[1] > scales[0], "{scales:?}");
    assert_eq!(rt.state.pinch(&pane), Some((1.0, false)), "settles back");
}

#[test]
fn spreading_past_the_threshold_zooms_once_and_pinching_restores() {
    let (pane, mut rt) = window();
    let seen = pinch(&mut rt.state, &pane, &[0.1; 6]);
    assert_eq!(rt.state.connection.zoomed.as_ref(), Some(&pane));
    // Past the threshold the pane stops following: the zoom took over.
    assert!(seen[1].expect("held").1 && !seen[3].expect("done").1);
    pinch(&mut rt.state, &pane, &[-0.1, 0.1, 0.1, 0.1]);
    assert!(rt.state.connection.zoomed.is_some(), "a wavering pinch");
    pinch(&mut rt.state, &pane, &[-0.1; 4]);
    assert_eq!(rt.state.connection.zoomed, None);
}

#[test]
fn a_two_finger_double_tap_toggles_zoom() {
    let (pane, mut rt) = window();
    assert!(rt.state.smart_magnify(&pane));
    assert_eq!(rt.state.connection.zoomed.as_ref(), Some(&pane));
    assert!(rt.state.smart_magnify(&pane));
    assert_eq!(rt.state.connection.zoomed, None);
}

#[test]
fn control_wheel_and_the_setting_off_are_no_gesture() {
    let (pane, mut rt) = window();
    let wheel = MagnifyEvent::new(0.5)
        .phase(GesturePhase::Moved)
        .wheel(true);
    assert!(!rt.state.magnify(&pane, wheel));
    rt.state.toggle_trackpad_gestures();
    assert!(!rt.state.smart_magnify(&pane));
    let spread = MagnifyEvent::new(0.5).phase(GesturePhase::Moved);
    assert!(!rt.state.magnify(&pane, spread));
    assert_eq!(rt.state.connection.zoomed, None);
}

/// A trackpad's sideways swipe over `pane` from `x` points into its grid.
fn swipe(desk: &mut Desk, pane: &ResourceId, x: f32, dx: f32) {
    let event = |dx: f32, phase| WheelEvent::new(dx, 0.0).phase(phase).precise(true);
    desk.swipe(pane, x, &event(0.0, GesturePhase::Began));
    for _ in 0..10 {
        desk.swipe(pane, x, &event(dx / 10.0, GesturePhase::Moved));
    }
    desk.swipe(pane, x, &event(0.0, GesturePhase::Ended));
}

#[test]
fn a_swipe_from_the_sidebar_s_edge_moves_it_and_one_from_the_middle_does_not() {
    let (pane, mut rt) = window();
    let desk = &mut rt.state;
    let shown = desk.sidebar_shown();
    let origin = desk.connection.origins[&pane][0];
    let edge = desk.connection.pane_stage_origin[0] - origin + 4.0;
    swipe(desk, &pane, edge + 300.0, -120.0);
    assert_eq!(desk.sidebar_shown(), shown, "from the middle of the pane");
    swipe(desk, &pane, edge, -40.0);
    assert_eq!(desk.sidebar_shown(), shown, "too short");
    let away = if shown { -120.0 } else { 120.0 };
    swipe(desk, &pane, edge, away);
    assert_eq!(desk.sidebar_shown(), !shown, "from the edge");
    swipe(desk, &pane, edge, away);
    assert_eq!(desk.sidebar_shown(), !shown, "the same way again leaves it");
    swipe(desk, &pane, edge, -away);
    assert_eq!(desk.sidebar_shown(), shown, "and back");
}
