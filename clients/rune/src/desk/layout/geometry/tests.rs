use super::*;
use phux_client_core::layout::{Group, LayoutState, SplitDir};
use phux_client_runtime::control::ControlOptions;
use phux_protocol::ids::ResourceId;

fn document() -> ArrangementDoc {
    ArrangementDoc {
        groups: vec![Group::with_id(
            [1; 16],
            "group".into(),
            LayoutState {
                tree: Some(LayoutNode::Split {
                    dir: SplitDir::Horizontal,
                    ratio: 0.5,
                    left: Box::new(LayoutNode::Leaf(ResourceId::local(1))),
                    right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
                }),
                ..LayoutState::default()
            },
        )],
        ..ArrangementDoc::default()
    }
}

fn owner(client: &Client) -> Owner {
    Owner {
        publication: Arc::downgrade(client.publication()),
        identity: Identity {
            namespace: 1,
            epoch: 1,
            server: Some(vec![1]),
            route: 1,
            selected: 1,
            session: SessionKey::new([1; 16]).unwrap(),
            arrangement: ArrangementKey::new([2; 16]).unwrap(),
        },
    }
}

#[test]
fn every_owner_replacement_discards_geometry_even_for_identical_numeric_ids() {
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
        |id: &mut Identity| id.selected += 1,
        |id: &mut Identity| id.session = SessionKey::new([3; 16]).unwrap(),
        |id: &mut Identity| id.arrangement = ArrangementKey::new([3; 16]).unwrap(),
    ] {
        let mut changed = initial.clone();
        change(&mut changed.identity);
        replacements.push(changed);
    }
    let doc = document();
    let candidate =
        super::super::with_ratio(doc.groups[0].state.tree.as_ref().unwrap(), &[], 0.3).unwrap();
    for replacement in replacements {
        let mut geometry = Geometry::default();
        geometry.reconcile(Some(initial.clone()), Some(&doc));
        assert!(geometry.ratios.record(&doc, [1; 16], &candidate).unwrap());
        assert_ne!(geometry.project(&doc), doc);
        assert!(
            !geometry.reconcile(Some(initial.clone()), Some(&doc)),
            "same witness retains"
        );
        assert_ne!(geometry.project(&doc), doc);
        assert!(geometry.reconcile(Some(replacement), Some(&doc)));
        assert_eq!(geometry.project(&doc), doc, "replacement clears");
    }
}

#[test]
fn removing_an_arrangement_witness_cannot_revive_its_previous_geometry() {
    let client = phux_client_runtime::Runtime::embedded(ControlOptions::default());
    let doc = document();
    let candidate =
        super::super::with_ratio(doc.groups[0].state.tree.as_ref().unwrap(), &[], 0.3).unwrap();
    let mut geometry = Geometry::default();
    geometry.reconcile(Some(owner(&client)), Some(&doc));
    geometry.ratios.record(&doc, [1; 16], &candidate).unwrap();
    geometry.reconcile(None, None);
    geometry.reconcile(Some(owner(&client)), Some(&doc));
    assert_eq!(geometry.project(&doc), doc);
}
