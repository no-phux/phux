//! Missing continuity must not hide canonical data or evict unrelated fetches.

use super::*;
use crate::control::organization::ReplicaAction;
use crate::control::{ControlOptions, ControlPlane, Pending};
use phux_client_core::layout::wire::from_protocol;
use phux_protocol::wire::frame::{CommandResult, Refusal};

fn owner(n: u8) -> SessionKey {
    SessionKey::new([n; 16]).unwrap()
}

fn record(n: u8) -> SessionRecord {
    let mut record = SessionRecord::new(owner(n), format!("session {n}"), Revision::new(1));
    record.arrangement = Some(key(n));
    record
}

fn value(n: u8) -> ArrangementValue {
    ArrangementValue::new(
        key(n),
        ArrangementOwner::Session(owner(n)),
        Revision::new(1),
        ArrangementDoc {
            groups: vec![ArrangementGroup::new(
                [n; 16],
                None,
                split(leaf(n * 2 - 1), leaf(n * 2)),
            )],
        },
    )
}

fn inventory(authority: u8, sessions: &[u8]) -> OrganizationPage {
    OrganizationPage::new(
        AuthorityId::new([authority; 16]).unwrap(),
        Revision::new(1),
        1,
    )
    .with_sessions(sessions.iter().map(|&n| record(n)).collect())
    .with_resources(
        sessions
            .iter()
            .flat_map(|&n| {
                (n * 2 - 1..=n * 2).map(move |id| {
                    ResourceRecord::new(resource(id), owner(n), Revision::new(1))
                        .with_live(Some(ResourceId::local(u32::from(id))))
                })
            })
            .collect(),
    )
}

fn two_sessions() -> OrganizationReplica {
    let mut replica = OrganizationReplica::new();
    replica.begin_seed(OrgFilter::All);
    replica.apply_page(inventory(1, &[1, 2]));
    replica.apply_arrangement(value(1));
    replica.apply_arrangement(value(2));
    replica
}

fn observed(replica: &OrganizationReplica, n: u8) -> (HandleDoc, TopologySnapshot) {
    let (key, revision, document, binding, snapshot) =
        replica.arrangement_document_observed(&owner(n)).unwrap();
    assert_eq!(
        replica.arrangement_document(&owner(n)),
        Some((key, revision, document.clone(), binding))
    );
    (document, snapshot)
}

fn private_geometry(replica: &OrganizationReplica, n: u8) -> ClientGeometry {
    let (canonical, snapshot) = observed(replica, n);
    let mut geometry = ClientGeometry::default();
    geometry.reconcile_observed(&canonical, &snapshot);
    geometry
        .record(&canonical, [n; 16], &resized(&canonical, 0, 0.4))
        .unwrap();
    geometry
}

fn assert_missing_evidence_keeps_canonical(
    replica: &OrganizationReplica,
    n: u8,
    expected: &HandleDoc,
    geometry: &mut ClientGeometry,
) {
    let (canonical, snapshot) = observed(replica, n);
    assert_eq!(&canonical, expected);
    assert_eq!(snapshot.group_token([n; 16]), None);
    geometry.reconcile_observed(&canonical, &snapshot);
    assert_eq!(geometry.project(&canonical).as_ref(), &canonical);
    // The returned tree remains usable by the existing tiler while evidence is missing.
    assert!(
        !phux_client_core::multi_pane::pane_rects(
            canonical.groups[0].state.tree.as_ref().unwrap(),
            (120, 40),
        )
        .is_empty()
    );
    assert_eq!(replica.arrangement(&key(n)), Some(&value(n)));
}

#[test]
fn authority_changing_scoped_seed_keeps_sibling_readable_after_selected_refetch() {
    let mut replica = two_sessions();
    let (selected, before_selected) = observed(&replica, 1);
    let (sibling, _) = observed(&replica, 2);
    let mut selected_geometry = private_geometry(&replica, 1);
    let mut sibling_geometry = private_geometry(&replica, 2);
    replica.begin_seed(OrgFilter::Session(owner(1)));
    replica.apply_page(inventory(2, &[1]));
    assert_missing_evidence_keeps_canonical(&replica, 1, &selected, &mut selected_geometry);
    assert_missing_evidence_keeps_canonical(&replica, 2, &sibling, &mut sibling_geometry);
    // This filter refetches ONLY the selected session, never its sibling.
    replica.apply_arrangement(value(1));
    let (selected_after, fresh) = observed(&replica, 1);
    assert_eq!(selected_after, selected);
    assert_ne!(
        fresh.group_token([1; 16]),
        before_selected.group_token([1; 16])
    );
    assert!(fresh.group_token([1; 16]).is_some());
    assert_missing_evidence_keeps_canonical(&replica, 2, &sibling, &mut sibling_geometry);
}

#[test]
fn full_seed_without_successful_arrangement_refetch_keeps_canonical_paintable() {
    let mut control = ControlPlane::new(std::time::Instant::now(), ControlOptions::default());
    control.organization = two_sessions();
    let (selected, _) = observed(&control.organization, 1);
    let (sibling, _) = observed(&control.organization, 2);
    let mut selected_geometry = private_geometry(&control.organization, 1);
    let mut sibling_geometry = private_geometry(&control.organization, 2);
    control.organization.begin_seed(OrgFilter::All);
    control.organization.apply_page(inventory(2, &[1, 2]));
    control.resolve_org_read(
        &Pending::OrgArrangement(key(1)),
        CommandResult::Refused(Refusal::StoreFailure {
            reason: "read unavailable".into(),
        }),
    );
    // The actual failed-refetch handler leaves canonical data intact. Missing
    // continuity clears only private ratios and must not prevent paint.
    assert_missing_evidence_keeps_canonical(
        &control.organization,
        1,
        &selected,
        &mut selected_geometry,
    );
    assert_missing_evidence_keeps_canonical(
        &control.organization,
        2,
        &sibling,
        &mut sibling_geometry,
    );
}

#[test]
fn uninventoried_fetches_preserve_each_others_documents_and_tokens() {
    let mut replica = OrganizationReplica::new();
    replica.apply_arrangement(value(1));
    let first = replica.topology_snapshots.get(&key(1)).unwrap().clone();
    replica.apply_arrangement(value(2));
    assert_eq!(replica.arrangement(&key(1)), Some(&value(1)));
    assert_eq!(replica.arrangement(&key(2)), Some(&value(2)));
    assert_eq!(replica.topology_snapshots.get(&key(1)), Some(&first));
    assert_eq!(replica.arrangements.len(), replica.topology_snapshots.len());
    // Repeated replies are not replacements just because owners are absent.
    replica.apply_arrangement(value(1));
    assert_eq!(replica.topology_snapshots.get(&key(1)), Some(&first));
    assert!(replica.arrangement(&key(2)).is_some());
}

#[test]
fn multipage_seed_preserves_interleaved_arrangement_replies_until_owners_install() {
    let mut replica = OrganizationReplica::new();
    replica.begin_seed(OrgFilter::All);
    let action = replica.apply_page(inventory(1, &[1]).with_next_cursor(Some(vec![1])));
    assert!(matches!(action, ReplicaAction::NextPage(_)));
    assert!(
        replica.session(&owner(1)).is_none(),
        "owner is buffered, not installed"
    );
    replica.apply_arrangement(value(1));
    let first = replica.topology_snapshots.get(&key(1)).unwrap().clone();
    replica.apply_arrangement(value(2));
    assert_eq!(replica.arrangement(&key(1)), Some(&value(1)));
    replica.apply_page(inventory(1, &[2]));
    assert!(replica.is_live());
    assert!(replica.session(&owner(1)).is_some());
    let (canonical, snapshot) = observed(&replica, 1);
    assert_eq!(snapshot, first);
    assert_eq!(
        canonical,
        from_protocol(&value(1).document, replica.handles()).0
    );
    // The post-seed refetch lane gates on cache presence, so K1 remains eligible.
    assert!(replica.arrangement(&key(1)).is_some());
    assert_eq!(replica.arrangements.len(), 2);
    assert_eq!(replica.topology_snapshots.len(), 2);
}

#[test]
fn known_session_replacement_does_not_sweep_uninventoried_sibling() {
    let mut replica = replica();
    replica.apply_arrangement(value(1));
    replica.apply_arrangement(value(2));
    let sibling = replica.topology_snapshots.get(&key(2)).unwrap().clone();
    let mut replacement = value(1);
    replacement.key = key(3);
    replica.apply_arrangement(replacement);
    assert!(replica.arrangement(&key(1)).is_none());
    assert!(!replica.topology_snapshots.contains_key(&key(1)));
    assert_eq!(replica.arrangement(&key(2)), Some(&value(2)));
    assert_eq!(replica.topology_snapshots.get(&key(2)), Some(&sibling));
    assert!(replica.arrangement(&key(3)).is_some());
}
