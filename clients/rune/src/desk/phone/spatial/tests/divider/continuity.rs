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
