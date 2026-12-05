//! The first deliberate canvas movement owns its axis.
use super::*;

#[test]
fn horizontal_pane_swipes_ignore_orthogonal_distance_and_commit_once() {
    for (dx, destination) in [(-27.0, 1), (-28.0, 3)] {
        let (client, mut rt) = fixture(true);
        let before = stored(&client);
        let (x, y) = swipe_origin(&rt, false);
        touch(&mut rt, Started, x, y);
        touch(&mut rt, Moved, x - 9.0, y - 1.0);
        touch(&mut rt, Moved, x + dx, y - 60.0);
        assert_eq!(rt.state.phone.as_ref().unwrap().travel, [dx, 0.0]);
        touch(&mut rt, Ended, x + dx, y - 60.0);
        settle_springs(&mut rt);
        assert_eq!(focus(&rt), id(destination));
        assert_eq!(stored(&client), before);
        no_input(&client);
    }
}

#[test]
fn the_trailing_edge_keeps_its_vertical_axis_after_horizontal_drift() {
    let (client, mut rt) = fixture(true);
    let (x, y) = swipe_origin(&rt, true);
    touch(&mut rt, Started, x, y);
    touch(&mut rt, Moved, x - 1.0, y - 9.0);
    touch(&mut rt, Moved, x - 100.0, y - 60.0);
    assert_eq!(rt.state.phone.as_ref().unwrap().travel, [0.0, -60.0]);
    touch(&mut rt, Ended, x - 100.0, y - 60.0);
    assert_eq!(focus(&rt), id(2), "down, not right");
    no_input(&client);
}

#[test]
fn a_reversed_pane_swipe_resists_the_boundary_without_paging() {
    let (client, mut rt) = fixture(true);
    let (x, y) = swipe_origin(&rt, false);
    touch(&mut rt, Started, x, y);
    touch(&mut rt, Moved, x - 30.0, y);
    touch(&mut rt, Moved, x + 60.0, y - 80.0);
    assert_eq!(rt.state.phone.as_ref().unwrap().travel, [12.0, 0.0]);
    touch(&mut rt, Ended, x + 60.0, y - 80.0);
    assert_eq!(focus(&rt), id(1));
    assert!(!rt.state.phone.as_ref().unwrap().swipe.paging);
    no_input(&client);
}

#[test]
fn the_final_touch_move_can_capture_an_axis_without_an_explicit_move_event() {
    let (client, mut rt) = fixture(true);
    let (x, y) = swipe_origin(&rt, false);
    touch(&mut rt, Started, x, y);
    touch(&mut rt, Ended, x - 80.0, y - 60.0);
    assert_eq!(focus(&rt), id(3));
    assert!(!rt.state.phone.as_ref().unwrap().navigating());
    no_input(&client);
}
