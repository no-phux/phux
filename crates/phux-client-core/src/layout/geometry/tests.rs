use std::borrow::Cow;

use crate::layout::{
    ArrangementDoc, ClientGeometry, GeometryError, Group, LayoutMutation, LayoutNode, LayoutState,
    NodePath, Slot, SplitDir, apply_mutation, set_ratio_at,
};
use crate::multi_pane::pane_rects;
use phux_protocol::ResourceId;

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn split(ratio: f32, left: LayoutNode, right: LayoutNode) -> LayoutNode {
    LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn shared() -> ArrangementDoc {
    ArrangementDoc::from_groups(vec![
        Group::with_id(
            [1; 16],
            "one".into(),
            LayoutState {
                tree: Some(split(
                    0.5,
                    LayoutNode::Leaf(id(1)),
                    split(0.4, LayoutNode::Leaf(id(2)), LayoutNode::Leaf(id(3))),
                )),
                focus: Some(id(1)),
            },
        ),
        Group::with_id(
            [2; 16],
            "two".into(),
            LayoutState {
                tree: Some(split(0.5, LayoutNode::Leaf(id(4)), LayoutNode::Leaf(id(5)))),
                focus: Some(id(4)),
            },
        ),
    ])
}

fn tree(doc: &ArrangementDoc, group: u8) -> &LayoutNode {
    doc.groups
        .iter()
        .find(|g| g.id == [group; 16])
        .unwrap()
        .state
        .tree
        .as_ref()
        .unwrap()
}

fn resized(doc: &ArrangementDoc, group: u8, path: &[bool], ratio: f32) -> LayoutNode {
    set_ratio_at(tree(doc, group), &NodePath::from_sides(path), ratio).unwrap()
}

#[test]
fn independent_owners_project_existing_tiler_without_mutating_canonical() {
    let shared = shared();
    let original = shared.clone();
    let mut a = ClientGeometry::default();
    let mut b = ClientGeometry::default();
    assert!(
        a.record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
            .unwrap()
    );
    assert_eq!(tree(&a.project(&shared), 1), &resized(&shared, 1, &[], 0.7));
    assert_eq!(b.project(&shared), Cow::Borrowed(&shared));
    assert!(
        b.record(&shared, [1; 16], &resized(&shared, 1, &[], 0.3))
            .unwrap()
    );
    let a_rects = pane_rects(tree(&a.project(&shared), 1), (120, 40));
    let b_rects = pane_rects(tree(&b.project(&shared), 1), (120, 40));
    let canonical_rects = pane_rects(tree(&shared, 1), (120, 40));
    assert!(a_rects[&id(1)].w > canonical_rects[&id(1)].w);
    assert!(b_rects[&id(1)].w < canonical_rects[&id(1)].w);
    assert_eq!(shared, original);
    a.clear();
    assert!(matches!(a.project(&shared), Cow::Borrowed(_)));
    assert_ne!(b.project(&shared).as_ref(), &shared);
}

#[test]
fn no_change_creates_no_overrides_and_tracks_new_shared_defaults() {
    let mut shared = shared();
    let mut geometry = ClientGeometry::default();
    assert!(!geometry.record(&shared, [1; 16], tree(&shared, 1)).unwrap());
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[], 0.6));
    geometry.reconcile(&shared);
    assert!(matches!(geometry.project(&shared), Cow::Borrowed(_)));
    assert_eq!(geometry.project(&shared).as_ref(), &shared);
}

#[test]
fn sequential_resizes_revert_only_the_changed_path_and_follow_defaults() {
    let mut shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    // Changing only the nested split must retain the root override.
    let next = resized(&geometry.project(&shared), 1, &[true], 0.8);
    assert!(geometry.record(&shared, [1; 16], &next).unwrap());
    assert!(!geometry.record(&shared, [1; 16], &next).unwrap());
    let reverted = resized(&geometry.project(&shared), 1, &[], 0.5);
    assert!(geometry.record(&shared, [1; 16], &reverted).unwrap());
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[], 0.6));
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[true], 0.2));
    geometry.reconcile(&shared);
    let expected = resized(&shared, 1, &[true], 0.8);
    assert_eq!(tree(&geometry.project(&shared), 1), &expected);
    // Reverting the last override removes the record entirely.
    assert!(geometry.record(&shared, [1; 16], tree(&shared, 1)).unwrap());
    assert!(matches!(geometry.project(&shared), Cow::Borrowed(_)));
}

#[test]
fn unchanged_effective_ratios_do_not_accidentally_pin_shared_defaults() {
    let mut shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    let unchanged = geometry.project(&shared).into_owned();
    assert!(
        !geometry
            .record(&shared, [1; 16], tree(&unchanged, 1))
            .unwrap()
    );
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[true], 0.6));
    geometry.reconcile(&shared);
    assert_eq!(
        tree(&geometry.project(&shared), 1),
        &resized(&shared, 1, &[], 0.7)
    );
}

#[test]
fn overridden_ratios_survive_shared_ratio_changes_even_when_temporarily_equal() {
    let mut shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[], 0.7));
    geometry.reconcile(&shared);
    assert!(!geometry.record(&shared, [1; 16], tree(&shared, 1)).unwrap());
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[], 0.2));
    geometry.reconcile(&shared);
    assert_eq!(
        tree(&geometry.project(&shared), 1),
        &resized(&shared, 1, &[], 0.7)
    );
}

#[test]
fn stable_group_identity_survives_selection_reorder_rename_lock_and_focus() {
    let mut shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    shared.select(1);
    shared.move_group(0, 1);
    shared.select(1);
    shared.rename_active("renamed".into());
    shared.groups[1].locked = true;
    shared.groups[1].state.focus = Some(id(2));
    geometry.reconcile(&shared);
    let projected = geometry.project(&shared);
    assert_eq!(projected.active, shared.active);
    assert_eq!(projected.groups[1].name, "renamed");
    assert!(projected.groups[1].locked);
    assert_eq!(projected.groups[1].state.focus, Some(id(2)));
    assert_eq!(tree(&projected, 1), &resized(&shared, 1, &[], 0.7));
    assert_eq!(tree(&projected, 2), tree(&shared, 2));
}

#[test]
fn slot_selection_and_default_preserve_geometry_membership_invalidates_only_its_group() {
    let mut shared = shared();
    shared.slots.push(Slot {
        strip: vec![id(1), id(6)],
        shown: 0,
        default: 0,
    });
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    geometry
        .record(&shared, [2; 16], &resized(&shared, 2, &[], 0.3))
        .unwrap();
    assert!(shared.show_tab(&id(6)));
    shared.slots[0].default = 1;
    geometry.reconcile(&shared);
    assert_eq!(
        tree(&geometry.project(&shared), 1),
        &resized(&shared, 1, &[], 0.7)
    );
    // A subsequent resize must use the newly shown leaf.
    let next = resized(&geometry.project(&shared), 1, &[true], 0.8);
    geometry.record(&shared, [1; 16], &next).unwrap();
    shared.slots[0].strip.push(id(7));
    assert_eq!(tree(&geometry.project(&shared), 1), tree(&shared, 1));
    geometry.reconcile(&shared);
    assert_eq!(tree(&geometry.project(&shared), 1), tree(&shared, 1));
    assert_eq!(
        tree(&geometry.project(&shared), 2),
        &resized(&shared, 2, &[], 0.3)
    );
}

#[test]
fn topology_mutations_reject_stale_trees_and_invalidate_only_affected_group() {
    let mutations = [
        LayoutMutation::Split {
            target: id(1),
            new_pane: id(6),
            dir: SplitDir::Vertical,
            ratio: 0.5,
        },
        LayoutMutation::Close { target: id(2) },
        LayoutMutation::Move {
            source: id(2),
            target: id(1),
            dir: SplitDir::Vertical,
            ratio: 0.5,
        },
        LayoutMutation::Swap {
            first: id(1),
            second: id(2),
        },
    ];
    for mutation in mutations {
        let mut shared = shared();
        let mut geometry = ClientGeometry::default();
        let stale = resized(&shared, 1, &[], 0.7);
        geometry.record(&shared, [1; 16], &stale).unwrap();
        geometry
            .record(&shared, [2; 16], &resized(&shared, 2, &[], 0.3))
            .unwrap();
        apply_mutation(&mut shared, &mutation).unwrap();
        assert_eq!(
            geometry.record(&shared, [1; 16], &stale),
            Err(GeometryError::TopologyChanged)
        );
        // Project guards against stale paths even before reconcile.
        assert_eq!(tree(&geometry.project(&shared), 1), tree(&shared, 1));
        geometry.reconcile(&shared);
        assert_eq!(tree(&geometry.project(&shared), 1), tree(&shared, 1));
        assert_eq!(
            tree(&geometry.project(&shared), 2),
            &resized(&shared, 2, &[], 0.3)
        );
    }
}

#[test]
fn reconcile_each_topology_fold_prevents_roundtrip_resurrection() {
    let mut shared = shared();
    let original = shared.clone();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    apply_mutation(
        &mut shared,
        &LayoutMutation::Split {
            target: id(1),
            new_pane: id(6),
            dir: SplitDir::Vertical,
            ratio: 0.5,
        },
    )
    .unwrap();
    geometry.reconcile(&shared);
    apply_mutation(&mut shared, &LayoutMutation::Close { target: id(6) }).unwrap();
    geometry.reconcile(&shared);
    assert_eq!(tree(&shared, 1), tree(&original, 1));
    assert!(matches!(geometry.project(&shared), Cow::Borrowed(_)));
}

#[test]
fn recording_after_missed_reconcile_starts_from_current_topology_defaults() {
    let mut shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    apply_mutation(
        &mut shared,
        &LayoutMutation::Split {
            target: id(1),
            new_pane: id(6),
            dir: SplitDir::Vertical,
            ratio: 0.5,
        },
    )
    .unwrap();
    // Its old root override is incompatible, even though a root split remains.
    let candidate = resized(&geometry.project(&shared), 1, &[false], 0.8);
    assert!(geometry.record(&shared, [1; 16], &candidate).unwrap());
    assert_eq!(tree(&geometry.project(&shared), 1), &candidate);
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[], 0.6));
    geometry.reconcile(&shared);
    assert_eq!(
        tree(&geometry.project(&shared), 1),
        &resized(&shared, 1, &[false], 0.8)
    );
}

#[test]
fn cross_group_move_invalidates_both_affected_groups() {
    let mut shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    geometry
        .record(&shared, [2; 16], &resized(&shared, 2, &[], 0.3))
        .unwrap();
    apply_mutation(
        &mut shared,
        &LayoutMutation::Move {
            source: id(2),
            target: id(4),
            dir: SplitDir::Vertical,
            ratio: 0.5,
        },
    )
    .unwrap();
    geometry.reconcile(&shared);
    assert!(matches!(geometry.project(&shared), Cow::Borrowed(_)));
}

#[test]
fn leaf_axis_and_shape_edits_are_rejected_atomically() {
    let shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    let before = geometry.project(&shared).into_owned();
    let replaced =
        tree(&before, 1).map(&mut |pane| if *pane == id(2) { id(99) } else { pane.clone() });
    let mut axis = tree(&before, 1).clone();
    if let LayoutNode::Split { dir, .. } = &mut axis {
        *dir = SplitDir::Vertical;
    }
    for invalid in [replaced, axis, LayoutNode::Leaf(id(1))] {
        assert_eq!(
            geometry.record(&shared, [1; 16], &invalid),
            Err(GeometryError::TopologyChanged)
        );
        assert_eq!(geometry.project(&shared).as_ref(), &before);
    }
    assert_eq!(
        geometry.record(&shared, [99; 16], tree(&shared, 1)),
        Err(GeometryError::GroupNotFound([99; 16]))
    );
}

#[test]
fn malformed_ratios_are_rejected_atomically_including_nested_splits() {
    let shared = shared();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    let before = geometry.project(&shared).into_owned();
    for bad in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, -0.1, 1.1] {
        let valid_root = resized(&before, 1, &[], 0.8);
        let candidate = set_ratio_at(&valid_root, &NodePath::from_sides(&[true]), bad).unwrap();
        assert!(matches!(
            geometry.record(&shared, [1; 16], &candidate),
            Err(GeometryError::InvalidRatio(_))
        ));
        assert_eq!(geometry.project(&shared).as_ref(), &before);
    }
}

#[test]
fn client_banked_zero_and_one_ratios_are_valid() {
    let mut shared = shared();
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[], 0.0));
    shared.groups[0].state.tree = Some(resized(&shared, 1, &[true], 1.0));
    let original = shared.clone();
    let mut geometry = ClientGeometry::default();
    let candidate = resized(&shared, 1, &[], 1.0);
    assert!(geometry.record(&shared, [1; 16], &candidate).unwrap());
    assert_eq!(tree(&geometry.project(&shared), 1), &candidate);
    assert!(geometry.record(&shared, [1; 16], tree(&shared, 1)).unwrap());
    assert_eq!(geometry.project(&shared).as_ref(), &shared);
    assert_eq!(shared, original);
}

#[test]
fn removed_empty_and_replaced_groups_do_not_recover_obsolete_geometry() {
    let mut shared = shared();
    let original = shared.clone();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    shared.groups.remove(0);
    geometry.reconcile(&shared);
    assert_eq!(geometry.project(&original).as_ref(), &original);
    shared = original.clone();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    shared.groups[0].state.tree = None;
    geometry.reconcile(&shared);
    assert_eq!(geometry.project(&original).as_ref(), &original);
    shared = original.clone();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    shared.groups[0].id = [9; 16];
    assert_eq!(geometry.project(&shared).as_ref(), &shared);
    geometry.reconcile(&shared);
    assert_eq!(geometry.project(&original).as_ref(), &original);
}

#[test]
fn later_canonical_topology_write_never_publishes_private_ratios() {
    use crate::layout::wire::{EntryBinding, HandleMap, to_protocol};
    use phux_protocol::ids::ResourceKey;
    use phux_protocol::wire::frame::ArrangementNode;

    let mut shared = shared();
    let original = shared.clone();
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&shared, [1; 16], &resized(&shared, 1, &[], 0.7))
        .unwrap();
    assert_eq!(shared, original);
    apply_mutation(
        &mut shared,
        &LayoutMutation::Split {
            target: id(2),
            new_pane: id(6),
            dir: SplitDir::Vertical,
            ratio: 0.6,
        },
    )
    .unwrap();
    let map = HandleMap::from_pairs(
        (1u8..=6).map(|n| (ResourceKey::new([n; 16]).unwrap(), Some(id(u32::from(n))))),
    );
    let written = to_protocol(&shared, &map, &EntryBinding::default()).unwrap();
    assert!(matches!(
        written.groups[0].tree,
        ArrangementNode::Split { ratio: 0.5, .. }
    ));
    geometry.reconcile(&shared);
    assert_eq!(geometry.project(&shared).as_ref(), &shared);
}
