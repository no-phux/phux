//! Rune's actual keyed gutter retains its native capture through rebuilds.
use super::*;

fn held() -> (std::sync::Arc<Client>, rune::Runtime<Desk>, f32, f32) {
    let (client, mut rt) = fixture(false);
    rt.set_viewport((1280.0, 720.0), 2.0);
    settle_springs(&mut rt);
    let (x, y) = rt.find("divider-[]").unwrap();
    let travel = rt.state.split_span(&Vec::new(), true) * 0.35;
    rt.pointer_down(x, y);
    rt.pointer_move(x + travel, y);
    rt.frame(TICK);
    assert!((ratio(&rt) - 0.6).abs() < 1e-6);
    (client, rt, x + travel, y)
}

fn late_move_and_up(client: &Client, rt: &mut rune::Runtime<Desk>, x: f32, y: f32) {
    assert!(!rt.state.connection.divider.dragging());
    assert!((ratio(rt) - 0.25).abs() < 1e-6);
    rt.pointer_move(x + 20.0, y);
    rt.frame(TICK);
    assert!(
        !rt.state.connection.divider.dragging(),
        "Move cannot synthesize a Down"
    );
    assert!((ratio(rt) - 0.25).abs() < 1e-6);
    rt.pointer_up(x + 20.0, y);
    rt.frame(TICK);
    assert!(
        (ratio(rt) - 0.25).abs() < 1e-6,
        "Up cannot become an arrow step"
    );
    no_write(client, rt);
}

#[test]
fn native_capture_cannot_resize_replacement_topology_after_an_earlier_poll() {
    let (client, mut rt, x, y) = held();
    let mut doc = stored(&client);
    doc.groups[0].state.tree =
        phux_client_core::layout::kill_pane(doc.groups[0].state.tree.as_ref().unwrap(), &id(2))
            .unwrap();
    install(&client, &doc, 2);
    poll(&mut rt);
    assert!(rt.find("divider-[]").is_some(), "root native key survives");
    late_move_and_up(&client, &mut rt, x, y);
    // A fresh press on that same key is a new capture, not a permanent tombstone.
    settle_springs(&mut rt);
    let (x, y) = rt.find("divider-[]").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 40.0, y);
    rt.frame(TICK);
    let committed = ratio(&rt);
    assert!(committed > 0.25);
    rt.pointer_up(x + 40.0, y);
    poll(&mut rt);
    assert!((ratio(&rt) - committed).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn native_capture_cannot_restart_after_a_route_refresh_but_keyboard_steps_still_work() {
    let (client, mut rt, x, y) = held();
    rt.state.left_server();
    rt.update(|d, _| {
        d.refresh_layout(&client);
    });
    poll(&mut rt);
    late_move_and_up(&client, &mut rt, x, y);
    rt.update(|_, tx| tx.focus("divider-[]", true));
    rt.frame(TICK);
    rt.key(crate::keys::plain(rune::Key::Right));
    rt.frame(TICK);
    assert!(
        (ratio(&rt) - 0.3).abs() < 1e-6,
        "standalone keyboard step remains valid"
    );
    no_write(&client, &rt);
}

#[test]
fn native_capture_is_retired_by_a_coalesced_topology_roundtrip() {
    let (client, mut rt, x, y) = held();
    let original = stored(&client);
    let mut changed = original.clone();
    changed.groups[0].state.tree =
        phux_client_core::layout::kill_pane(changed.groups[0].state.tree.as_ref().unwrap(), &id(2))
            .unwrap();
    install(&client, &changed, 2);
    install(&client, &original, 3);
    poll(&mut rt);
    late_move_and_up(&client, &mut rt, x, y);
}

#[test]
fn another_groups_roundtrip_does_not_retire_the_native_capture() {
    let (client, mut rt, x, y) = held();
    let original = stored(&client);
    let mut changed = original.clone();
    changed.groups[1].state.tree = Some(split(
        SplitDir::Horizontal,
        0.5,
        LayoutNode::Leaf(id(5)),
        LayoutNode::Leaf(id(6)),
    ));
    install(&client, &changed, 2);
    install(&client, &original, 3);
    poll(&mut rt);
    assert!(rt.state.connection.divider.dragging());
    assert!((ratio(&rt) - 0.6).abs() < 1e-6);
    rt.pointer_move(x + 20.0, y);
    rt.frame(TICK);
    let committed = ratio(&rt);
    assert!(committed > 0.6);
    rt.pointer_up(x + 20.0, y);
    poll(&mut rt);
    assert!((ratio(&rt) - committed).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn native_escape_discards_preview_but_retains_preexisting_private_geometry() {
    let (client, mut rt) = fixture(false);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    settle_springs(&mut rt);
    let (x, y) = rt.find("divider-[]").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_move(x + 40.0, y);
    rt.frame(TICK);
    assert!(ratio(&rt) > 0.4);
    rt.key(crate::keys::plain(rune::Key::Escape));
    rt.pointer_up(x + 40.0, y);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.4).abs() < 1e-6);
    no_write(&client, &rt);
}
