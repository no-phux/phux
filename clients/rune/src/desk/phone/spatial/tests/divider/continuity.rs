//! Runtime per-fold tokens, not final topology or revision-gap guesses.
use super::*;

fn remove_nested_leaf(doc: &ArrangementDoc) -> ArrangementDoc {
    let mut changed = doc.clone();
    changed.groups[0].state.tree =
        phux_client_core::layout::kill_pane(changed.groups[0].state.tree.as_ref().unwrap(), &id(2))
            .unwrap();
    changed
}

#[test]
fn coalesced_topology_roundtrip_retires_only_the_changed_groups_geometry() {
    let (client, mut rt) = fixture(false);
    let mut original = stored(&client);
    original.groups[1].state.tree = Some(split(
        SplitDir::Horizontal,
        0.5,
        LayoutNode::Leaf(id(5)),
        LayoutNode::Leaf(id(6)),
    ));
    install(&client, &original, 2);
    poll(&mut rt);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    let projected = rt.state.effective_arrangement(&client).unwrap().1;
    let other = &projected.groups[1];
    let resized =
        crate::desk::layout::with_ratio(other.state.tree.as_ref().unwrap(), &[], 0.65).unwrap();
    assert!(
        rt.state
            .record_client_geometry(&client, other.id, &resized)
            .unwrap()
    );
    install(&client, &remove_nested_leaf(&original), 3);
    install(&client, &original, 4);
    // No frontend observation between either canonical fold.
    poll(&mut rt);
    assert!(
        (ratio(&rt) - 0.25).abs() < 1e-6,
        "A->B->A retires the affected group"
    );
    let projected = rt.state.effective_arrangement(&client).unwrap().1;
    assert!(
        (root_ratio(projected.groups[1].state.tree.as_ref().unwrap()) - 0.65).abs() < 1e-6,
        "unaffected group's geometry survives"
    );
    no_write(&client, &rt);
}

#[test]
fn a_candidate_prepared_before_coalesced_topology_folds_is_refused() {
    let (client, mut rt) = fixture(false);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    let projected = rt.state.effective_arrangement(&client).unwrap().1;
    let group = &projected.groups[0];
    let candidate =
        crate::desk::layout::with_ratio(group.state.tree.as_ref().unwrap(), &[false], 0.65)
            .unwrap();
    let original = stored(&client);
    install(&client, &remove_nested_leaf(&original), 2);
    install(&client, &original, 3);
    assert!(
        rt.state
            .record_client_geometry(&client, group.id, &candidate)
            .is_err()
    );
    let projected = rt.state.effective_arrangement(&client).unwrap().1;
    assert!((root_ratio(projected.groups[0].state.tree.as_ref().unwrap()) - 0.25).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn another_groups_coalesced_folds_do_not_refuse_an_unaffected_candidate() {
    let (client, mut rt) = fixture(false);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    let projected = rt.state.effective_arrangement(&client).unwrap().1;
    let group = &projected.groups[0];
    let candidate =
        crate::desk::layout::with_ratio(group.state.tree.as_ref().unwrap(), &[false], 0.65)
            .unwrap();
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
    assert!(
        rt.state
            .record_client_geometry(&client, group.id, &candidate)
            .unwrap()
    );
    assert!((ratio(&rt) - 0.4).abs() < 1e-6);
    no_write(&client, &rt);
}

#[test]
fn coalesced_metadata_reorder_ratios_and_slot_defaults_do_not_retire_geometry() {
    let (client, mut rt) = fixture(false);
    let mut doc = stored(&client);
    doc.groups[1].state.tree = Some(LayoutNode::Leaf(id(6)));
    doc.add_tab(&id(5), &id(1)).unwrap();
    install(&client, &doc, 2);
    poll(&mut rt);
    rt.update(|d, _| d.drag_divider(Vec::new(), 0.4, true));
    let mut changed = at(&client, 0.6);
    changed.groups[0].name = "renamed".into();
    changed.groups[0].locked = true;
    changed.slots[0].default = 1;
    changed.groups.swap(0, 1);
    changed.active = 1;
    install(&client, &changed, 3);
    install(&client, &doc, 4);
    poll(&mut rt);
    assert!((ratio(&rt) - 0.4).abs() < 1e-6);
    no_write(&client, &rt);
}
