//! A record's parent means two things: for a terminal, where it was opened
//! from; for a kind that can't be without one, what it lives and dies with.
//! Only the second ties anything. And a store may hold parents no request
//! could make, so nothing that follows one may go round or run out of stack.

use phux_core::{
    Actor, Applied, Command, NewResource, Op, OperationId, Org, Refusal, Registry, ResourceKey,
    ResourceKind, SessionKey, SessionLifetime, TerminateMode,
};

use crate::layout_steps::document;
use crate::support::{Harness, local, shell, tab, two_sessions};

fn opened_from(parent: ResourceKey) -> NewResource {
    NewResource {
        parent: Some(parent),
        ..shell()
    }
}

/// `h` as it starts from a store in which these resources have these
/// parents.
fn restart_with(h: &mut Harness, parents: &[(ResourceKey, ResourceKey)]) {
    let org = h.reg.org();
    let mut resources: Vec<_> = org.resources().cloned().collect();
    for (child, parent) in parents {
        let row = resources.iter_mut().find(|row| row.key == *child);
        row.expect("a resource").provenance.parent = Some(*parent);
    }
    let org = Org::restore(
        *org.authority(),
        org.instance(),
        org.sessions().cloned(),
        resources,
        org.arrangements().cloned(),
        org.receipts().cloned(),
    );
    h.reg = Registry::new(org.expect("1.x opens this store"));
}

/// The one opened from a stopping terminal stays, so it keeps the tab.
#[test]
fn a_terminal_opened_from_another_keeps_a_locked_tab_without_it() {
    let (mut h, work, _) = two_sessions();
    let first = h.shell_in(work);
    let second = h.create_resource(work, opened_from(first));
    h.show(work, vec![tab(1, vec![local(1, first), local(2, second)])]);
    h.lock(work, 1);
    h.judge(&h.terminating(first)).expect("the second stays");
    h.judge(&h.terminating(second))
        .expect_err("now nothing would stay");
}

/// It is its own terminal: it stays where it is, and what is bound to the
/// one that moves still goes along.
#[test]
fn a_move_leaves_what_was_only_opened_from_the_moved_terminal() {
    let (mut h, work, other) = two_sessions();
    let first = h.shell_in(work);
    let second = h.create_resource(work, opened_from(first));
    let child = h.create_resource(work, document(first));
    let of_second = h.create_resource(work, document(second));
    let moved = h.move_resource(first, work, other).expect("move");
    let at = |h: &Harness, key| h.resource(key).session;
    assert_eq!([first, child].map(|key| at(&h, key)), [other, other]);
    assert_eq!([second, of_second].map(|key| at(&h, key)), [work, work]);
    h.undo(moved.operation).expect("undo");
    assert_eq!([first, child].map(|key| at(&h, key)), [work, work]);
}

#[test]
fn a_live_terminal_has_no_children_but_what_is_bound_to_it() {
    let (mut h, work, _) = two_sessions();
    let first = h.shell_in(work);
    h.create_resource(work, opened_from(first));
    let child = h.create_resource(work, document(first));
    let id = |key| h.reg.resource_id(&key).expect("live");
    assert_eq!(h.reg.children(id(first)), [id(child)]);
}

/// Every request that asks what is bound to what, on every resource. Each
/// may be refused; all come back.
fn ask_everything(h: &mut Harness, sessions: [SessionKey; 2]) {
    let all: Vec<_> = h.reg.org().resources().map(|row| row.key).collect();
    for resource in all {
        let here = h.resource(resource).session;
        let there = sessions[usize::from(here == sessions[0])];
        if let Ok(moved) = h.run(h.moving(resource, there)) {
            h.undo(moved.operation).ok();
        }
        h.move_resource(resource, here, there).ok();
        h.run(h.terminating(resource)).ok();
    }
    h.run(Op::SessionDelete {
        session: sessions[0],
    })
    .ok();
    h.run(Op::SessionKill {
        session: sessions[1],
    })
    .ok();
}

/// Two that name each other, and one that names itself, whatever they are.
#[test]
fn parents_that_go_round_are_followed_nowhere() {
    let kinds: [fn(ResourceKey) -> NewResource; 2] = [opened_from, document];
    for left in kinds {
        for right in kinds {
            let (mut h, work, other) = two_sessions();
            let root = h.shell_in(work);
            let left = h.create_resource(work, left(root));
            let right = h.create_resource(work, right(root));
            // Closing one asks of the others whether they would stay.
            let bystander = h.shell_in(work);
            let slots = vec![local(1, bystander), local(2, left), local(3, right)];
            h.show(work, vec![tab(1, slots), tab(2, vec![local(4, root)])]);
            h.lock(work, 1);
            h.lock(work, 2);
            restart_with(&mut h, &[(left, right), (right, left), (root, root)]);
            h.run(h.terminating(bystander)).expect("the others stay");
            ask_everything(&mut h, [work, other]);
        }
    }
}

fn send(org: &mut Org, op: Op, n: u8) -> Result<Applied, Refusal> {
    let command = Command {
        operation: OperationId::from_bytes([n; 16]),
        op,
    };
    let mut keys = phux_core::SequentialKeys::new(*b"longwalk");
    let applied = phux_core::apply(
        org,
        &command,
        &Actor::owner(),
        phux_core::Stamp(9),
        &mut keys,
    )?;
    org.commit(&applied.transition);
    Ok(applied)
}

/// However many were opened one from another, or bound one to another by
/// damage: how long the row is costs no stack.
#[test]
fn a_long_row_of_parents_costs_no_stack() {
    for kind in [ResourceKind::Terminal, ResourceKind::Document] {
        let mut h = Harness::new();
        let work = h.create_session("work", SessionLifetime::Persistent);
        let other = h.create_session("other", SessionLifetime::Persistent);
        let root = h.shell_in(work);
        let last = h.create_resource(work, document(root));
        let bystander = h.shell_in(work);
        h.show(
            work,
            vec![tab(1, vec![local(1, bystander), local(2, last)])],
        );
        h.lock(work, 1);
        let org = h.reg.org();
        let mut sessions: Vec<_> = org.sessions().cloned().collect();
        let mut resources: Vec<_> = org.resources().cloned().collect();
        let middle = resources.iter().find(|row| {
            let same = if kind == ResourceKind::Terminal {
                root
            } else {
                last
            };
            row.key == same
        });
        let middle = middle.expect("a resource").clone();
        let mut parent = root;
        let session = sessions.iter_mut().find(|row| row.key == work);
        let members = &mut session.expect("a session").members;
        for n in 0..4000_u16 {
            let mut key = [0xbb; 16];
            key[14..].copy_from_slice(&n.to_be_bytes());
            let mut row = middle.clone();
            row.key = ResourceKey::from_bytes(key);
            row.provenance.parent = Some(parent);
            parent = row.key;
            members.push(row.key);
            resources.push(row);
        }
        let row = resources.iter_mut().find(|row| row.key == last);
        row.expect("the last").provenance.parent = Some(parent);
        let restored = Org::restore(
            *org.authority(),
            org.instance(),
            sessions,
            resources,
            org.arrangements().cloned(),
            [],
        );
        let mut org = restored.expect("1.x opens this store");
        let activation = |key: ResourceKey| {
            let row = org.resource(&key).expect("a resource");
            row.activation.as_ref().expect("launched").id
        };
        let stop = |resource| Op::ResourceTerminate {
            resource,
            activation: activation(resource),
            mode: TerminateMode::Graceful,
        };
        let (first, second) = (stop(bystander), stop(root));
        // The far end stays through both: it is bound to neither.
        send(&mut org, first, 1).expect("the last one stays");
        send(&mut org, second, 3).expect("the last one stays");
        let revision = |key| org.session(&key).expect("a session").revision;
        let asked = Op::ResourceMove {
            resource: root,
            from: work,
            from_expected: revision(work),
            to: other,
            to_expected: revision(other),
        };
        send(&mut org, asked, 2).expect("the move");
        let went = org.resources().filter(|row| row.session == other).count();
        // Of the documents the first is the root's own.
        let goes = if kind == ResourceKind::Terminal { 1 } else { 2 };
        assert_eq!(went, goes, "{kind}");
    }
}
