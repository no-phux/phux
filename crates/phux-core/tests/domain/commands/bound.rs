//! What is bound to a resource follows it between sessions.
use super::*;
use crate::layout_steps::document;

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
