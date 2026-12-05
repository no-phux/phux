use super::*;
use phux_protocol::ids::ResourceKey;
use phux_protocol::wire::frame::{ArrangementGroup, EntryRef};

fn leaf(n: u8) -> ArrangementNode {
    ArrangementNode::Leaf(EntryRef::new(
        [n; 16],
        EntryTarget::Member(ResourceKey::new([n; 16]).unwrap()),
    ))
}

fn document() -> ArrangementDoc {
    ArrangementDoc {
        groups: vec![
            ArrangementGroup::new(
                [1; 16],
                None,
                ArrangementNode::Split {
                    dir: SplitDirection::Horizontal,
                    ratio: 0.25,
                    first: Box::new(leaf(1)),
                    second: Box::new(leaf(2)),
                },
            ),
            ArrangementGroup::new([2; 16], None, leaf(3)),
        ],
    }
}

#[test]
fn each_fold_changes_only_affected_group_and_roundtrip_never_reuses_token() {
    let mut clock = TopologyClock::default();
    let a = document();
    let first = clock.observe(None, &a);
    let mut b = a.clone();
    b.groups[0].tree = leaf(1);
    let second = clock.observe(Some(&first), &b);
    let third = clock.observe(Some(&second), &a);
    assert_ne!(first.group_token([1; 16]), second.group_token([1; 16]));
    assert_ne!(first.group_token([1; 16]), third.group_token([1; 16]));
    assert_eq!(first.group_token([2; 16]), third.group_token([2; 16]));
}

#[test]
fn normalized_metadata_ratios_group_order_and_slot_default_do_not_advance_tokens() {
    let mut clock = TopologyClock::default();
    let mut a = document();
    let ArrangementNode::Split { first, .. } = &mut a.groups[0].tree else {
        panic!()
    };
    let ArrangementNode::Leaf(entry) = first.as_mut() else {
        panic!()
    };
    let ArrangementNode::Leaf(tab) = leaf(4) else {
        panic!()
    };
    entry.tabs.push(tab);
    let observed = clock.observe(None, &a);
    let mut b = a;
    b.groups[0].name = Some("renamed".into());
    b.groups[0].locked = true;
    let ArrangementNode::Split { first, ratio, .. } = &mut b.groups[0].tree else {
        panic!()
    };
    *ratio = 0.6;
    let ArrangementNode::Leaf(entry) = first.as_mut() else {
        panic!()
    };
    let mut new_default = entry.tabs.remove(0);
    new_default.tabs.push(entry.clone());
    new_default.shown_at = 1;
    *entry = new_default;
    b.groups.swap(0, 1);
    assert_eq!(clock.observe(Some(&observed), &b), observed);
    // Membership, not the selected/default representative, is topology.
    let ArrangementNode::Split { first, .. } = &mut b.groups[1].tree else {
        panic!()
    };
    let ArrangementNode::Leaf(entry) = first.as_mut() else {
        panic!()
    };
    entry.tabs.clear();
    let changed = clock.observe(Some(&observed), &b);
    assert_ne!(changed.group_token([1; 16]), observed.group_token([1; 16]));
    assert_eq!(changed.group_token([2; 16]), observed.group_token([2; 16]));
}

#[test]
fn removal_and_forgotten_arrangement_allocate_fresh_tokens_without_tombstones() {
    let mut clock = TopologyClock::default();
    let a = document();
    let first = clock.observe(None, &a);
    let mut removed = a.clone();
    removed.groups.remove(0);
    let absent = clock.observe(Some(&first), &removed);
    assert_eq!(absent.groups.len(), 1);
    assert_eq!(absent.group_token([1; 16]), None);
    let restored = clock.observe(Some(&absent), &a);
    assert_ne!(restored.group_token([1; 16]), first.group_token([1; 16]));
    assert_eq!(restored.group_token([2; 16]), first.group_token([2; 16]));
    let refetched = clock.observe(None, &a);
    assert_ne!(
        refetched.group_token([1; 16]),
        restored.group_token([1; 16])
    );
}

#[test]
fn checked_counter_exhaustion_permanently_fails_closed() {
    let mut clock = TopologyClock {
        next: Some(u64::MAX),
    };
    let a = document();
    // Two fresh groups cannot both obtain a token: refuse the whole snapshot.
    let unavailable = clock.observe(None, &a);
    assert!(unavailable.groups.is_empty());
    assert_eq!(clock.next, None);
    assert_eq!(
        clock.observe(Some(&unavailable), &a),
        TopologySnapshot::default()
    );
}

#[test]
fn exhausted_clock_cannot_lend_the_last_token_to_another_fold() {
    let mut clock = TopologyClock {
        next: Some(u64::MAX),
    };
    let mut a = document();
    a.groups.truncate(1);
    let last = clock.observe(None, &a);
    assert!(last.group_token([1; 16]).is_some());
    assert!(
        clock
            .observe(Some(&last), &a)
            .group_token([1; 16])
            .is_none()
    );
}
