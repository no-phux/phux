mod availability;

use super::*;
use phux_client_core::layout::{ClientGeometry, NodePath, set_ratio_at};
use phux_protocol::ResourceId;
use phux_protocol::ids::{AuthorityId, ResourceKey};
use phux_protocol::wire::frame::{
    AgentEvent, ArrangementDoc, ArrangementGroup, ArrangementNode, ArrangementOwner, EntryRef,
    EntryTarget, OrgFilter, OrganizationPage, ResourceRecord, SessionRecord, SplitDirection,
};

fn session() -> SessionKey {
    SessionKey::new([1; 16]).unwrap()
}

fn key(n: u8) -> ArrangementKey {
    ArrangementKey::new([n; 16]).unwrap()
}

fn resource(n: u8) -> ResourceKey {
    ResourceKey::new([n; 16]).unwrap()
}

fn leaf(n: u8) -> ArrangementNode {
    ArrangementNode::Leaf(EntryRef::new([n; 16], EntryTarget::Member(resource(n))))
}

fn split(left: ArrangementNode, right: ArrangementNode) -> ArrangementNode {
    ArrangementNode::Split {
        dir: SplitDirection::Horizontal,
        ratio: 0.25,
        first: Box::new(left),
        second: Box::new(right),
    }
}

fn document() -> ArrangementDoc {
    ArrangementDoc {
        groups: vec![
            ArrangementGroup::new([1; 16], None, split(split(leaf(1), leaf(2)), leaf(3))),
            ArrangementGroup::new([2; 16], None, split(leaf(4), leaf(5))),
        ],
    }
}

fn seed(
    replica: &mut OrganizationReplica,
    filter: OrgFilter,
    arrangement: Option<ArrangementKey>,
    authority: u8,
) {
    replica.begin_seed(filter);
    let mut record = SessionRecord::new(session(), "work", Revision::new(1));
    record.arrangement = arrangement;
    replica.apply_page(
        OrganizationPage::new(
            AuthorityId::new([authority; 16]).unwrap(),
            Revision::new(1),
            1,
        )
        .with_sessions(vec![record])
        .with_resources(
            (1..=6)
                .map(|n| {
                    ResourceRecord::new(resource(n), session(), Revision::new(1))
                        .with_live(Some(ResourceId::local(u32::from(n))))
                })
                .collect(),
        ),
    );
}

fn replica() -> OrganizationReplica {
    let mut replica = OrganizationReplica::new();
    seed(&mut replica, OrgFilter::All, Some(key(1)), 1);
    replica
}

fn install(replica: &mut OrganizationReplica, doc: ArrangementDoc, revision: u64) {
    replica.apply_arrangement(ArrangementValue::new(
        key(1),
        ArrangementOwner::Session(session()),
        Revision::new(revision),
        doc,
    ));
}

fn read(replica: &OrganizationReplica) -> (HandleDoc, TopologySnapshot) {
    let (key, revision, doc, _, snapshot) =
        replica.arrangement_document_observed(&session()).unwrap();
    assert_eq!(replica.arrangement(&key).unwrap().revision, revision);
    (doc, snapshot)
}

fn resized(doc: &HandleDoc, index: usize, ratio: f32) -> phux_client_core::layout::LayoutNode {
    set_ratio_at(
        doc.groups[index].state.tree.as_ref().unwrap(),
        &NodePath::root(),
        ratio,
    )
    .unwrap()
}

#[test]
fn actual_folds_a_b_a_without_frontend_reads_retire_only_changed_group() {
    let mut replica = replica();
    let a = document();
    install(&mut replica, a.clone(), 1);
    let (canonical, initial) = read(&replica);
    let mut geometry = ClientGeometry::default();
    geometry.reconcile_observed(&canonical, &initial);
    geometry
        .record(&canonical, [1; 16], &resized(&canonical, 0, 0.4))
        .unwrap();
    geometry
        .record(&canonical, [2; 16], &resized(&canonical, 1, 0.7))
        .unwrap();
    let mut b = a.clone();
    b.groups[0].tree = split(leaf(1), leaf(3));
    install(&mut replica, b, 2);
    install(&mut replica, a, 3);
    // The consumer makes NO read between the two actual canonical cache folds.
    let (restored, observed) = read(&replica);
    assert_eq!(canonical, restored);
    assert_ne!(initial.group_token([1; 16]), observed.group_token([1; 16]));
    assert_eq!(initial.group_token([2; 16]), observed.group_token([2; 16]));
    geometry.reconcile_observed(&restored, &observed);
    let projected = geometry.project(&restored);
    assert_eq!(projected.groups[0], restored.groups[0]);
    assert_eq!(
        projected.groups[1].state.tree.as_ref(),
        Some(&resized(&restored, 1, 0.7))
    );
    // Evidence is not a canonical write field; legacy read is unchanged.
    assert_eq!(
        replica.arrangement_document(&session()).unwrap().2,
        restored
    );
    assert_eq!(replica.arrangement(&key(1)).unwrap().document, document());
}

#[test]
fn wire_fold_evidence_includes_members_that_handle_projection_cannot_show() {
    let mut replica = replica();
    replica.handles.remove_key(&resource(2));
    let a = document();
    install(&mut replica, a.clone(), 1);
    let (before, first) = read(&replica);
    let mut b = a;
    b.groups[0].tree = split(leaf(1), leaf(3));
    install(&mut replica, b, 2);
    let (after, second) = read(&replica);
    assert_eq!(before, after, "handle pruning hides the removed leaf");
    assert_ne!(first.group_token([1; 16]), second.group_token([1; 16]));
}

#[test]
fn metadata_ratio_group_order_and_local_focus_do_not_retire_private_ratios() {
    let mut replica = replica();
    install(&mut replica, document(), 1);
    let (canonical, first) = read(&replica);
    let mut geometry = ClientGeometry::default();
    geometry.reconcile_observed(&canonical, &first);
    geometry
        .record(&canonical, [1; 16], &resized(&canonical, 0, 0.4))
        .unwrap();
    let mut next = document();
    next.groups[0].name = Some("renamed".into());
    next.groups[0].locked = true;
    if let ArrangementNode::Split { ratio, .. } = &mut next.groups[0].tree {
        *ratio = 0.6;
    }
    next.groups.swap(0, 1);
    install(&mut replica, next, 99); // Revision gaps are not topology evidence.
    replica.apply_event(
        Some(2),
        &AgentEvent::SessionRenamed {
            session: session(),
            name: "metadata".into(),
            revision: Revision::new(100),
        },
    );
    let (mut latest, observed) = read(&replica);
    assert_eq!(first, observed);
    latest.active = 1;
    latest.groups[1].state.focus = Some(ResourceId::local(3));
    geometry.reconcile_observed(&latest, &observed);
    assert_eq!(
        geometry.project(&latest).groups[1].state.tree.as_ref(),
        Some(&resized(&latest, 1, 0.4))
    );
}

#[test]
fn slot_default_choice_preserves_tokens_but_membership_changes_do_not() {
    let mut replica = replica();
    let mut a = document();
    let mut entry = EntryRef::new([3; 16], EntryTarget::Member(resource(3)));
    entry
        .tabs
        .push(EntryRef::new([6; 16], EntryTarget::Member(resource(6))));
    a.groups[0].tree = split(leaf(1), ArrangementNode::Leaf(entry.clone()));
    install(&mut replica, a.clone(), 1);
    let (canonical, first) = read(&replica);
    let mut geometry = ClientGeometry::default();
    geometry.reconcile_observed(&canonical, &first);
    geometry
        .record(&canonical, [1; 16], &resized(&canonical, 0, 0.4))
        .unwrap();
    let mut chosen = entry.tabs.remove(0);
    chosen.tabs.push(entry);
    chosen.shown_at = 1;
    a.groups[0].tree = split(leaf(1), ArrangementNode::Leaf(chosen));
    install(&mut replica, a.clone(), 2);
    let (selected, second) = read(&replica);
    assert_eq!(first, second);
    geometry.reconcile_observed(&selected, &second);
    assert_eq!(
        geometry.project(&selected).groups[0].state.tree.as_ref(),
        Some(&resized(&selected, 0, 0.4))
    );
    a.groups[0].tree = split(leaf(1), leaf(6));
    install(&mut replica, a, 3);
    let (changed, third) = read(&replica);
    geometry.reconcile_observed(&changed, &third);
    assert_eq!(geometry.project(&changed).as_ref(), &changed);
}

#[test]
fn arrangement_deletion_and_reinsertion_do_not_reuse_tokens() {
    let mut replica = replica();
    install(&mut replica, document(), 1);
    let (_, first) = read(&replica);
    replica.apply_event(
        Some(2),
        &AgentEvent::ArrangementChanged {
            arrangement: key(1),
            owner: ArrangementOwner::Session(session()),
            revision: None,
        },
    );
    assert!(replica.arrangement_document_observed(&session()).is_none());
    assert!(replica.arrangements.is_empty());
    assert!(replica.topology_snapshots.is_empty());
    install(&mut replica, document(), 1);
    assert_ne!(
        first.group_token([1; 16]),
        read(&replica).1.group_token([1; 16])
    );
}

#[test]
fn reset_and_authority_replacement_retire_evidence_without_reusing_counter() {
    let mut replica = replica();
    install(&mut replica, document(), 1);
    let (_, first) = read(&replica);
    replica.reset();
    assert!(replica.topology_snapshots.is_empty());
    seed(&mut replica, OrgFilter::All, Some(key(1)), 1);
    install(&mut replica, document(), 1);
    let (_, second) = read(&replica);
    assert_ne!(first.group_token([1; 16]), second.group_token([1; 16]));
    seed(&mut replica, OrgFilter::All, Some(key(1)), 2);
    let (canonical, missing) = read(&replica);
    assert_eq!(
        replica.arrangement_document(&session()).unwrap().2,
        canonical
    );
    assert_eq!(missing.group_token([1; 16]), None);
    install(&mut replica, document(), 1);
    let (_, third) = read(&replica);
    assert_ne!(second.group_token([1; 16]), third.group_token([1; 16]));
}

#[test]
fn full_seed_and_session_deletion_retire_both_caches() {
    for delete_session in [false, true] {
        let mut replica = replica();
        install(&mut replica, document(), 1);
        let (_, first) = read(&replica);
        if delete_session {
            replica.apply_event(
                Some(2),
                &AgentEvent::SessionDeleted {
                    session: session(),
                    name: "work".into(),
                    revision: Revision::new(2),
                },
            );
        } else {
            replica.begin_seed(OrgFilter::All);
            replica.apply_page(OrganizationPage::new(
                AuthorityId::new([1; 16]).unwrap(),
                Revision::new(2),
                2,
            ));
        }
        assert!(replica.arrangements.is_empty());
        assert!(replica.topology_snapshots.is_empty());
        seed(&mut replica, OrgFilter::All, Some(key(1)), 1);
        install(&mut replica, document(), 1);
        assert_ne!(
            first.group_token([1; 16]),
            read(&replica).1.group_token([1; 16])
        );
    }
}

#[test]
fn session_seed_journal_and_reply_replacements_retire_old_arrangement() {
    for mode in 0..3 {
        let mut replica = replica();
        install(&mut replica, document(), 1);
        let (_, first) = read(&replica);
        match mode {
            0 => seed(&mut replica, OrgFilter::Session(session()), Some(key(2)), 1),
            1 => {
                replica.apply_event(
                    Some(2),
                    &AgentEvent::ArrangementChanged {
                        arrangement: key(2),
                        owner: ArrangementOwner::Session(session()),
                        revision: Some(Revision::new(1)),
                    },
                );
            }
            _ => replica.apply_arrangement(ArrangementValue::new(
                key(2),
                ArrangementOwner::Session(session()),
                Revision::new(1),
                document(),
            )),
        }
        assert!(!replica.arrangements.contains_key(&key(1)));
        assert!(!replica.topology_snapshots.contains_key(&key(1)));
        install(&mut replica, document(), 1);
        assert_ne!(
            first.group_token([1; 16]),
            read(&replica).1.group_token([1; 16])
        );
    }
}

#[test]
fn current_cache_storage_remains_bounded_under_arrangement_identity_churn() {
    let mut replica = replica();
    for n in 1..100 {
        replica.apply_arrangement(ArrangementValue::new(
            key(n),
            ArrangementOwner::Session(session()),
            Revision::new(1),
            document(),
        ));
        assert_eq!(replica.arrangements.len(), 1);
        assert_eq!(replica.topology_snapshots.len(), 1);
    }
}

#[test]
fn first_observation_or_unavailable_evidence_cannot_preserve_unfenced_geometry() {
    let mut replica = replica();
    install(&mut replica, document(), 1);
    let (canonical, observed) = read(&replica);
    let mut geometry = ClientGeometry::default();
    geometry
        .record(&canonical, [1; 16], &resized(&canonical, 0, 0.4))
        .unwrap();
    geometry.reconcile_observed(&canonical, &observed);
    assert_eq!(geometry.project(&canonical).as_ref(), &canonical);
    geometry
        .record(&canonical, [1; 16], &resized(&canonical, 0, 0.4))
        .unwrap();
    geometry.reconcile_observed(&canonical, &TopologySnapshot::default());
    assert_eq!(geometry.project(&canonical).as_ref(), &canonical);
    geometry.clear();
    geometry
        .record(&canonical, [1; 16], &resized(&canonical, 0, 0.4))
        .unwrap();
    geometry.reconcile_observed(&canonical, &observed);
    assert_eq!(geometry.project(&canonical).as_ref(), &canonical);
}
