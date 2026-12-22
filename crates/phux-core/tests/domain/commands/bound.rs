//! What is bound to a resource follows it between sessions.
use super::*;
use crate::layout_steps::document;
use crate::oracle::{entries, groups};
use crate::support::{local, tab};

/// Sessions `a` (persistent) and `b`, with a terminal and its document in
/// `a`.
fn bound() -> (Harness, [SessionKey; 2], [ResourceKey; 2]) {
    let mut h = Harness::new();
    let a = h.create_session("a", SessionLifetime::Persistent);
    let b = h.create_session("b", SessionLifetime::Persistent);
    let terminal = h.shell_in(a);
    let child = h.create_resource(a, document(terminal));
    (h, [a, b], [terminal, child])
}

#[test]
fn a_move_carries_bound_children_and_undo_brings_them_back() {
    let (mut h, [a, b], [terminal, child]) = bound();
    let bystander = h.shell_in(a);
    let moved = h.move_resource(terminal, a, b).expect("move");
    assert_eq!(h.session(b).members, [terminal, child]);
    assert_eq!(h.session(a).members, [bystander]);
    let announced: Vec<_> = (moved.transition.events.iter())
        .filter_map(|event| match event {
            Event::MembershipChanged { resource, .. } => Some(*resource),
            _ => None,
        })
        .collect();
    assert_eq!(announced, [terminal, child], "each move is announced");

    h.undo(moved.operation).expect("undo");
    assert_eq!(h.session(b).members, []);
    assert_eq!(h.session(a).members, [bystander, terminal, child]);
}

/// The child goes even when it is the last thing in an ephemeral session, so
/// the session ends instead of living on around it.
#[test]
fn a_bound_child_does_not_keep_an_ephemeral_session() {
    let mut h = Harness::new();
    let quick = h.create_session("quick", SessionLifetime::Ephemeral);
    let work = h.create_session("work", SessionLifetime::Persistent);
    let terminal = h.session(quick).members[0];
    let child = h.create_resource(quick, document(terminal));
    h.move_resource(terminal, quick, work).expect("move");
    assert!(h.reg.org().session(&quick).is_none());
    assert_eq!(h.session(work).members, [terminal, child]);
}

/// A batch that names the child too moves it once, in either order.
#[test]
fn naming_a_bound_child_beside_its_parent_moves_it_once() {
    for reversed in [false, true] {
        let (mut h, [a, b], mut resources) = bound();
        if reversed {
            resources.reverse();
        }
        h.run(Op::ResourceMoveMany {
            resources: resources.to_vec(),
            sources: vec![SourcePin {
                session: a,
                expected: h.session(a).revision,
            }],
            to: b,
            to_expected: h.session(b).revision,
        })
        .expect("move");
        assert_eq!(h.session(b).members, resources);
    }
}

/// The groups `s` shows, each as the members of its slots.
fn shown(h: &Harness, s: SessionKey) -> Vec<Vec<ResourceKey>> {
    let org = h.reg.org();
    groups(org, org.session(&s))
        .iter()
        .map(|g| entries(g).filter_map(EntryRef::resource).collect())
        .collect()
}

/// A document someone had open stays visible: it arrives in a tab of its own
/// in the same commit, because the mover places only the pane it named. One
/// that had no place gets none, and undo puts the old layout back.
#[test]
fn a_visible_child_is_placed_where_its_parent_goes() {
    let (mut h, [a, b], [terminal, child]) = bound();
    let second = h.create_resource(a, document(terminal));
    let hidden = h.create_resource(a, document(terminal));
    let resident = h.shell_in(b);
    h.show(b, vec![tab(7, vec![local(7, resident)])]);
    let before = vec![
        tab(1, vec![local(1, terminal), local(2, child)]),
        tab(2, vec![local(3, second)]),
    ];
    h.show(a, before);
    let layout = shown(&h, a);

    let moved = h.move_resource(terminal, a, b).expect("move");
    assert_eq!(shown(&h, a), Vec::<Vec<_>>::new());
    assert_eq!(shown(&h, b), [vec![resident], vec![child, second]]);
    assert!(h.session(b).members.contains(&hidden));
    let changes = moved.transition.events.iter();
    let layouts = changes.filter(|e| matches!(e, Event::ArrangementChanged { .. }));
    assert_eq!(layouts.count(), 4, "three prunes and one placement");

    h.undo(moved.operation).expect("undo");
    assert_eq!(shown(&h, a), layout);
    assert_eq!(shown(&h, b), [vec![resident]]);
}

/// A child the batch names is the caller's to place, as its parent is.
#[test]
fn a_named_child_is_left_to_the_caller_to_place() {
    let (mut h, [a, b], [terminal, child]) = bound();
    h.show(a, vec![tab(1, vec![local(1, terminal), local(2, child)])]);
    h.run(Op::ResourceMoveMany {
        resources: vec![terminal, child],
        sources: vec![SourcePin {
            session: a,
            expected: h.session(a).revision,
        }],
        to: b,
        to_expected: h.session(b).revision,
    })
    .expect("move");
    assert_eq!(shown(&h, b), Vec::<Vec<_>>::new());
}

/// What happens to a carried child on its own does not block the undo; it
/// only has to be where the move put it.
#[test]
fn a_change_to_a_carried_child_does_not_block_undo() {
    let (mut h, [a, b], [terminal, child]) = bound();
    let rename = |h: &mut Harness, resource| {
        let name = Some("notes".to_owned());
        h.run(Op::ResourceRename { resource, name })
            .expect("rename")
    };
    let moved = h.move_resource(terminal, a, b).expect("move");
    rename(&mut h, child);
    let undone = h.undo(moved.operation).expect("undo");
    assert_eq!(h.session(a).members, [terminal, child]);
    // The undo is a move too, and so is undoing it.
    h.run(Op::ResourceRename {
        resource: child,
        name: None,
    })
    .expect("rename");
    h.undo(undone.operation).expect("redo");
    assert_eq!(h.session(b).members, [terminal, child]);

    // The pane itself still pins the undo, and a child gone elsewhere does.
    let (mut h, [a, b], [terminal, _]) = bound();
    let moved = h.move_resource(terminal, a, b).expect("move");
    rename(&mut h, terminal);
    assert!(matches!(
        h.undo(moved.operation),
        Err(Refusal::Conflict { .. })
    ));
}

/// Undo takes back what the move did and no more: a child that was in the
/// destination already stays there when its parent leaves again.
#[test]
fn undo_leaves_a_child_the_move_did_not_bring() {
    let (mut h, [a, b], [terminal, child]) = bound();
    h.move_resource(child, a, b).expect("the child alone");
    let moved = h.move_resource(terminal, a, b).expect("move");
    h.undo(moved.operation).expect("undo");
    assert_eq!(h.session(a).members, [terminal]);
    assert_eq!(h.session(b).members, [child]);
}
