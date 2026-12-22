use super::*;
use phux_client_core::layout::{Group, LayoutState, SplitDir};
use phux_client_runtime::control::ControlOptions;
use phux_protocol::ids::ResourceId;

/// Group `n`, splitting terminals `left` and `right` evenly.
fn group(n: u8, left: u32, right: u32) -> Group {
    Group::with_id(
        [n; 16],
        "group".into(),
        LayoutState {
            tree: Some(LayoutNode::Split {
                dir: SplitDir::Horizontal,
                ratio: 0.5,
                left: Box::new(LayoutNode::Leaf(ResourceId::local(left))),
                right: Box::new(LayoutNode::Leaf(ResourceId::local(right))),
            }),
            ..LayoutState::default()
        },
    )
}

fn document() -> ArrangementDoc {
    ArrangementDoc {
        groups: vec![group(1, 1, 2)],
        ..ArrangementDoc::default()
    }
}

/// Another session's owner on the same link, and its arrangement.
fn elsewhere(client: &Client) -> (Owner, ArrangementDoc) {
    let mut other = owner(client);
    other.identity.live = 2;
    other.identity.session = SessionKey::new([4; 16]).unwrap();
    other.identity.arrangement = ArrangementKey::new([5; 16]).unwrap();
    let doc = ArrangementDoc {
        groups: vec![group(9, 8, 9)],
        ..ArrangementDoc::default()
    };
    (other, doc)
}

/// Drag `group`'s root divider of `doc` to `ratio` in this window.
fn drag(geometry: &mut Geometry, doc: &ArrangementDoc, group: [u8; 16], ratio: f32) {
    let tree = doc
        .groups
        .iter()
        .find(|candidate| candidate.id == group)
        .and_then(|group| group.state.tree.as_ref());
    let resized = tree.and_then(|tree| super::super::with_ratio(tree, &[], ratio));
    let Some(resized) = resized else {
        panic!("{group:?} has no root split")
    };
    assert!(matches!(
        geometry.ratios.record(doc, group, &resized),
        Ok(true)
    ));
}

/// The root ratio `geometry` shows for `doc`'s group at `index`.
fn shown(geometry: &mut Geometry, doc: &ArrangementDoc, index: usize) -> f32 {
    match geometry.project(doc).groups[index].state.tree {
        Some(LayoutNode::Split { ratio, .. }) => ratio,
        _ => panic!("group {index} has no root split"),
    }
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-6
}

fn owner(client: &Client) -> Owner {
    Owner {
        publication: Arc::downgrade(client.publication()),
        identity: Identity {
            namespace: 1,
            epoch: 1,
            server: Some(vec![1]),
            route: 1,
            live: 1,
            session: SessionKey::new([1; 16]).unwrap(),
            arrangement: ArrangementKey::new([2; 16]).unwrap(),
        },
    }
}

#[test]
fn a_replaced_link_discards_geometry_even_for_identical_numeric_ids() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let peer = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let initial = owner(&client);
    let mut replacements = Vec::new();
    let mut changed = initial.clone();
    changed.publication = Arc::downgrade(peer.publication());
    replacements.push(changed);
    for change in [
        |id: &mut Identity| id.namespace += 1,
        |id: &mut Identity| id.epoch += 1,
        |id: &mut Identity| id.server = Some(vec![2]),
        |id: &mut Identity| id.route += 1,
    ] {
        let mut changed = initial.clone();
        change(&mut changed.identity);
        replacements.push(changed);
    }
    let doc = document();
    let (other, other_doc) = elsewhere(&client);
    for replacement in replacements {
        let mut geometry = Geometry::default();
        geometry.reconcile(Some(initial.clone()), Some(&doc));
        drag(&mut geometry, &doc, [1; 16], 0.3);
        assert!(
            !geometry.reconcile(Some(initial.clone()), Some(&doc)),
            "same witness retains"
        );
        assert!(near(shown(&mut geometry, &doc, 0), 0.3));
        // Both what is on screen and what is set aside go with the link.
        geometry.reconcile(Some(other.clone()), Some(&other_doc));
        drag(&mut geometry, &other_doc, [9; 16], 0.7);
        geometry.reconcile(Some(initial.clone()), Some(&doc));
        assert_eq!(geometry.away.len(), 1);
        assert!(geometry.reconcile(Some(replacement), Some(&doc)));
        assert_eq!(geometry.project(&doc), doc, "replacement clears");
        assert!(geometry.away.is_empty(), "nothing waits for the old link");
        assert!(geometry.reconcile(Some(initial.clone()), Some(&doc)));
        assert_eq!(
            geometry.project(&doc),
            doc,
            "and coming back revives nothing"
        );
    }
}

#[test]
fn another_incarnation_of_the_session_never_sees_its_ratios() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let doc = document();
    for change in [
        |id: &mut Identity| id.live += 1,
        |id: &mut Identity| id.arrangement = ArrangementKey::new([3; 16]).unwrap(),
    ] {
        let mut replacement = owner(&client);
        change(&mut replacement.identity);
        let mut geometry = Geometry::default();
        geometry.reconcile(Some(owner(&client)), Some(&doc));
        drag(&mut geometry, &doc, [1; 16], 0.3);
        assert!(geometry.reconcile(Some(replacement), Some(&doc)));
        assert_eq!(geometry.project(&doc), doc);
    }
}

#[test]
fn showing_another_session_and_coming_back_keeps_each_sessions_ratios() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let home = owner(&client);
    let doc = document();
    let (other, other_doc) = elsewhere(&client);
    let mut geometry = Geometry::default();
    geometry.reconcile(Some(home.clone()), Some(&doc));
    drag(&mut geometry, &doc, [1; 16], 0.3);
    for round in 0..3 {
        assert!(geometry.reconcile(Some(other.clone()), Some(&other_doc)));
        if round == 0 {
            assert_eq!(
                geometry.project(&other_doc),
                other_doc,
                "its own, not home's"
            );
            drag(&mut geometry, &other_doc, [9; 16], 0.7);
        }
        assert!(near(shown(&mut geometry, &other_doc, 0), 0.7));
        assert!(geometry.reconcile(Some(home.clone()), Some(&doc)));
        assert!(near(shown(&mut geometry, &doc, 0), 0.3), "home as it was");
        assert_eq!(geometry.away.len(), 1, "one entry a session, however often");
    }
}

#[test]
fn a_document_that_is_not_held_yet_sets_ratios_aside_without_painting_them() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let doc = document();
    let mut geometry = Geometry::default();
    geometry.reconcile(Some(owner(&client)), Some(&doc));
    drag(&mut geometry, &doc, [1; 16], 0.3);
    assert!(geometry.reconcile(None, None));
    assert!(!geometry.owned());
    assert_eq!(geometry.project(&doc), doc, "nobody witnesses these ratios");
    assert!(geometry.reconcile(Some(owner(&client)), Some(&doc)));
    assert!(near(shown(&mut geometry, &doc, 0), 0.3));
}

#[test]
fn a_reconnect_cannot_revive_the_previous_connections_geometry() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let doc = document();
    let mut geometry = Geometry::default();
    geometry.reconcile(Some(owner(&client)), Some(&doc));
    drag(&mut geometry, &doc, [1; 16], 0.3);
    // The link drops, then the same ids come back on a new connection.
    geometry.reconcile(None, None);
    let mut again = owner(&client);
    again.identity.epoch += 1;
    geometry.reconcile(Some(again), Some(&doc));
    assert_eq!(geometry.project(&doc), doc);
    assert!(geometry.away.is_empty());
}

#[test]
fn a_tree_that_changed_while_away_drops_only_that_splits_ratio() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let home = owner(&client);
    let mut doc = document();
    doc.groups.push(group(2, 3, 4));
    let (other, other_doc) = elsewhere(&client);
    let mut geometry = Geometry::default();
    geometry.reconcile(Some(home.clone()), Some(&doc));
    drag(&mut geometry, &doc, [1; 16], 0.3);
    drag(&mut geometry, &doc, [2; 16], 0.6);
    geometry.reconcile(Some(other), Some(&other_doc));
    // Another client replaced a pane of the first tab meanwhile.
    let mut changed = doc.clone();
    changed.groups[0] = group(1, 1, 7);
    geometry.reconcile(Some(home), Some(&changed));
    assert!(
        near(shown(&mut geometry, &changed, 0), 0.5),
        "its split is gone"
    );
    assert!(
        near(shown(&mut geometry, &changed, 1), 0.6),
        "the other is kept"
    );
}

#[test]
fn a_departed_sessions_ratios_are_dropped() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let home = owner(&client);
    let doc = document();
    let (other, other_doc) = elsewhere(&client);
    let mut geometry = Geometry::default();
    geometry.reconcile(Some(home.clone()), Some(&doc));
    drag(&mut geometry, &doc, [1; 16], 0.3);
    geometry.reconcile(Some(other), Some(&other_doc));
    geometry.forget_departed(std::slice::from_ref(&home));
    assert_eq!(geometry.away.len(), 1, "a living session keeps its entry");
    geometry.forget_departed(&[]);
    assert!(geometry.away.is_empty());
    geometry.reconcile(Some(home), Some(&doc));
    assert_eq!(geometry.project(&doc), doc);
}
