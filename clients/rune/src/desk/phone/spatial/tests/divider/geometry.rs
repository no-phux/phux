//! Ownership and canonical/edit admission through the desktop interface.

use super::*;

fn effective(rt: &mut rune::Runtime<Desk>, client: &Client) -> ArrangementDoc {
    rt.state.effective_arrangement(client).unwrap().1
}

#[test]
fn desks_sharing_the_same_runtime_still_have_independent_geometry() {
    let (client, mut a) = fixture(true);
    let mut desk = crate::test_support::window();
    desk.link.heard = true;
    desk.connection.client = Some(client.clone());
    // A newly opened window samples the existing runtime snapshot; its
    // sibling already drained the initial topology observation.
    desk.connection.topology = client.topology();
    desk.connection.status = client.status();
    a.update(|d, _| d.set_divider(&[], 0.4));
    let b_doc = desk.effective_arrangement(&client).unwrap().1;
    assert!((ratio(&a) - 0.4).abs() < 1e-6);
    assert!((root_ratio(b_doc.groups[0].state.tree.as_ref().unwrap()) - 0.25).abs() < 1e-6);
    desk.set_divider(&[], 0.7);
    poll(&mut a);
    let b_doc = desk.effective_arrangement(&client).unwrap().1;
    assert!((ratio(&a) - 0.4).abs() < 1e-6);
    assert!((root_ratio(b_doc.groups[0].state.tree.as_ref().unwrap()) - 0.7).abs() < 1e-6);
    assert!(desk.connection.layout_ops.is_empty());
    no_write(&client, &a);
}

#[test]
fn a_route_replacement_clears_ratios_even_when_all_numeric_ids_match() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    rt.state.left_server();
    rt.update(|d, _| {
        d.refresh_layout(&client);
    });
    assert!((ratio(&rt) - 0.25).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn an_unattached_window_moves_no_divider_on_cached_handles() {
    let (client, mut rt) = fixture(true);
    rt.state.connection.status = phux_client_runtime::control::Status::Closed;
    rt.update(|d, _| d.set_divider(&[], 0.6));
    assert!((ratio(&rt) - 0.25).abs() < 1e-6);
    no_write(&client, &rt);
}

/// The window loses sight of its session (no topology row names it), then
/// sees it again, with `meanwhile` run in between. Nothing is owned, and so
/// nothing can be moved, while it is out of sight.
fn out_of_sight(client: &Client, rt: &mut rune::Runtime<Desk>, meanwhile: impl FnOnce()) {
    let topology = rt.state.connection.topology.take();
    assert!(rt.state.effective_arrangement(client).is_none());
    rt.update(|d, _| d.set_divider(&[], 0.8));
    meanwhile();
    rt.state.connection.topology = topology;
    rt.update(|d, _| {
        d.refresh_layout(client);
    });
}

#[test]
fn an_unavailable_session_sets_geometry_aside_and_takes_it_up_unchanged() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    out_of_sight(&client, &mut rt, || {});
    assert!((ratio(&rt) - 0.4).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn a_tree_replaced_while_its_session_was_unavailable_retires_its_geometry() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    let original = stored(&client);
    let mut replaced = original.clone();
    let tree = replaced.groups[0].state.tree.as_ref();
    let Some(Ok(without)) = tree.map(|tree| phux_client_core::layout::kill_pane(tree, &id(2)))
    else {
        panic!("the first tab holds pane 2")
    };
    replaced.groups[0].state.tree = without;
    // The old tree is back before the window looks again: only the
    // runtime's per-fold evidence says it ever left.
    out_of_sight(&client, &mut rt, || {
        install(&client, &replaced, 2);
        install(&client, &original, 3);
    });
    assert!((ratio(&rt) - 0.25).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn topology_in_another_group_does_not_discard_the_resized_group() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    let mut doc = stored(&client);
    doc.groups[1].state.tree = Some(split(
        SplitDir::Horizontal,
        0.5,
        LayoutNode::Leaf(id(5)),
        LayoutNode::Leaf(id(6)),
    ));
    install(&client, &doc, 2);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.4).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn slot_choice_keeps_ratios_but_slot_membership_invalidates_them() {
    let (client, mut rt) = fixture(true);
    let mut doc = stored(&client);
    doc.groups[1].state.tree = None;
    doc.add_tab(&id(5), &id(1)).unwrap();
    install(&client, &doc, 2);
    poll(&mut rt);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    let mut doc = stored(&client);
    doc.show_tab(&id(5));
    install(&client, &doc, 3);
    poll(&mut rt);
    assert!(
        (ratio(&rt) - 0.4).abs() < 1e-6,
        "slot defaults are not topology"
    );
    let mut doc = stored(&client);
    doc.add_tab(&id(6), &id(1)).unwrap();
    install(&client, &doc, 4);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.25).abs() < 1e-6, "membership is topology");
    no_write(&client, &rt);
}

#[test]
fn the_private_interface_accepts_banked_endpoints_without_changing_native_defaults() {
    let (client, mut rt) = fixture(true);
    let doc = effective(&mut rt, &client);
    let group = &doc.groups[0];
    let candidate =
        crate::desk::layout::with_ratio(group.state.tree.as_ref().unwrap(), &[], 0.0).unwrap();
    assert!(
        rt.state
            .record_client_geometry(&client, group.id, &candidate)
            .unwrap()
    );
    assert!(ratio(&rt).abs() < 1e-6);
    assert!(
        !rt.state
            .record_client_geometry(&client, group.id, &candidate)
            .unwrap()
    );
    assert!(
        (root_ratio(stored(&client).groups[0].state.tree.as_ref().unwrap()) - 0.25).abs() < 1e-6
    );
    no_write(&client, &rt);
}

#[test]
fn changed_leaves_and_missing_captured_groups_are_refused_atomically() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    let group = stored(&client).groups[0].id;
    assert!(
        rt.state
            .record_client_geometry(&client, group, &LayoutNode::Leaf(id(1)))
            .is_err()
    );
    let tree = effective(&mut rt, &client).groups[0]
        .state
        .tree
        .clone()
        .unwrap();
    assert!(
        rt.state
            .record_client_geometry(&client, [0; 16], &tree)
            .is_err()
    );
    assert!((ratio(&rt) - 0.4).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn canonical_native_tab_submission_after_resize_contains_only_shared_ratios() {
    let (client, mut rt) = fixture(true);
    rt.update(|d, _| d.set_divider(&[], 0.4));
    no_write(&client, &rt);
    rt.state.write_tab(&client, &id(6)).expect("tab admitted");
    let writes: Vec<_> = outbound(&client)
        .into_iter()
        .filter_map(|frame| match frame {
            FrameKind::Command {
                command: Command::ArrangementReplace { document, .. },
                ..
            } => Some(document),
            _ => None,
        })
        .collect();
    assert_eq!(writes.len(), 1, "the topology edit, not resize, publishes");
    let phux_protocol::wire::frame::ArrangementNode::Split { ratio, .. } = writes[0].groups[0].tree
    else {
        panic!("split")
    };
    assert!(
        (ratio - 0.25).abs() < 1e-6,
        "the actual wire command stays canonical"
    );
}
