//! A divider's ratio ahead of the server: an arrow step moves the panes at
//! once and on the stage's spring, a released drag stays where it was
//! dropped, and the replica's ratio takes over once it has the write.

use super::fixture::{doc, fixture, install, poll, settle_springs};
use super::*;
use crate::test_support::drive::TICK;

fn ratio(rt: &rune::Runtime<Desk>) -> f32 {
    match rt.state.connection.layout.as_ref() {
        Some(&LayoutNode::Split { ratio, .. }) => ratio,
        other => panic!("not a split: {other:?}"),
    }
}

/// The fixture's arrangement with its root divider at `ratio`.
fn at(ratio: f32) -> phux_client_core::layout::ArrangementDoc {
    let mut changed = doc();
    let Some(LayoutNode::Split { ratio: r, .. }) = changed.groups[0].state.tree.as_mut() else {
        panic!("split")
    };
    *r = ratio;
    changed
}

fn gutter(rt: &rune::Runtime<Desk>) -> f32 {
    rt.presented("divider-[]").expect("the divider").0[0]
}

#[test]
fn an_arrow_step_moves_at_once_and_holds_until_the_server_has_it() {
    let (client, mut rt) = fixture(false);
    // Room for the step: the fixture's phone-sized window holds every
    // pane at its floor.
    rt.set_viewport((1280.0, 720.0), 2.0);
    settle_springs(&mut rt);
    let from = gutter(&rt);
    // What the divider's arrow key does.
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.3, true));
    assert!((ratio(&rt) - 0.3).abs() < 1e-6, "shown before any echo");
    rt.frame(TICK);
    rt.frame(TICK * 3.0);
    let moving = gutter(&rt);
    settle_springs(&mut rt);
    let to = gutter(&rt);
    assert!(to > from + 1.0, "the step moves the gutter: {from} to {to}");
    assert!(
        moving > from + 0.5 && moving < to - 0.5,
        "on a spring: {moving}"
    );
    poll(&mut rt);
    assert!(
        (ratio(&rt) - 0.3).abs() < 1e-6,
        "a poll before the echo keeps it"
    );
    assert!(rt.state.connection.divider.ahead());
    install(&client, &at(0.3), 2);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.3).abs() < 1e-6);
    assert!(!rt.state.connection.divider.ahead(), "the replica has it");
    // Another client's ratio shows from then on.
    install(&client, &at(0.6), 3);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.6).abs() < 1e-6);
}

#[test]
fn a_dropped_divider_stays_put_until_the_echo_and_a_refusal_puts_it_back() {
    let (_client, mut rt) = fixture(false);
    let (x, y) = rt.find("divider-[]").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 60.0, y);
    rt.frame(TICK);
    let dragged = ratio(&rt);
    assert!(dragged > 0.25, "the drag previews");
    rt.pointer_up(x + 60.0, y);
    rt.frame(TICK);
    assert!(
        (ratio(&rt) - dragged).abs() < 1e-6,
        "no snap back on release"
    );
    poll(&mut rt);
    assert!((ratio(&rt) - dragged).abs() < 1e-6, "nor on the next poll");
    let operation = *rt
        .state
        .connection
        .layout_ops
        .iter()
        .next()
        .expect("the write");
    rt.update(move |d, _| d.divider_answered(operation, true));
    poll(&mut rt);
    assert!(
        (ratio(&rt) - 0.25).abs() < 1e-6,
        "a refused write shows the server's ratio again"
    );
}

#[test]
fn an_accepted_write_gives_way_once_the_replica_moves_on() {
    let (client, mut rt) = fixture(false);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.3, true));
    let operation = *rt
        .state
        .connection
        .layout_ops
        .iter()
        .next()
        .expect("the write");
    rt.update(move |d, _| d.divider_answered(operation, false));
    poll(&mut rt);
    assert!((ratio(&rt) - 0.3).abs() < 1e-6, "answered, not yet heard");
    // The server kept a ratio of its own (rounded, or another write won).
    install(&client, &at(0.35), 2);
    poll(&mut rt);
    assert!(
        (ratio(&rt) - 0.35).abs() < 1e-6,
        "the replica's ratio shows"
    );
    assert!(!rt.state.connection.divider.ahead());
}
