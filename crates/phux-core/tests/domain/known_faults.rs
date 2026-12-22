//! Faults core has today, each reproduced here and expected to fail.
//!
//! A test here states the right behavior and is marked `#[should_panic]`, so
//! it passes while the fault exists and fails the moment it is fixed. Then
//! delete the attribute, move the test to its topic, and take its [`Fault`]
//! out of [`KNOWN`], so the random sequences start enforcing it.

use phux_core::{ArrangementOwner, CreatePlacement, EntryRef, Op, SessionLifetime};

use crate::layout_steps::document;
use crate::oracle::Fault;
use crate::support::{INSTANCE, local, remote, shell, tab, two_sessions};

/// What `invariants_hold_after_every_step` tolerates.
pub const KNOWN: &[Fault] = &[
    Fault::ChildMovedAlone,
    Fault::LockedTabMovedAway,
    Fault::RemotePaneEndedWithSession,
];

/// A bound child can be moved away from its parent. Refusing it
/// takes away something people can do today, so it is the owner's call.
#[test]
#[should_panic(expected = "broke [ChildMovedAlone]")]
fn a_bound_child_cannot_leave_its_parent() {
    let (mut h, work, other) = two_sessions();
    let terminal = h.shell_in(work);
    let child = h.create_resource(work, document(terminal));
    let _ = h.judge(&h.moving(child, other));
}

/// Moving the last pane out of a locked tab removes the tab.
#[test]
#[should_panic(expected = "broke [LockedTabMovedAway]")]
fn a_locked_tab_survives_a_move() {
    let (mut h, work, other) = two_sessions();
    let pane = h.shell_in(work);
    h.show(work, vec![tab(1, vec![local(1, pane)])]);
    h.lock(work, 1);
    let _ = h.judge(&h.moving(pane, other));
}

/// A split beside a pane that sits behind another in its slot is refused,
/// though `@N` names any pane of a slot (`docs/organization.md`).
#[test]
#[should_panic(expected = "beside the whole slot")]
fn a_split_beside_a_hidden_slot_tab_splits_its_slot() {
    let (mut h, work, _) = two_sessions();
    let (front, behind) = (h.shell_in(work), h.shell_in(work));
    let slot = EntryRef::from_strip(vec![local(1, front), local(2, behind)], 0).expect("a slot");
    h.show(work, vec![tab(1, vec![slot])]);
    let beside = CreatePlacement::Beside {
        entry: [2; 16],
        resource: behind,
        instance: INSTANCE,
        activation: phux_core::ActivationId::FIRST,
        dir: phux_core::SplitDir::Vertical,
        ratio: 0.5,
    };
    h.create(Some(work), shell(), Some(beside))
        .expect("beside the whole slot");
}

/// One pane can be given two places. The refusal has to wait until the
/// clients that write such layouts are fixed and stored ones are repaired.
#[test]
#[should_panic(expected = "broke [PlacedTwice]")]
fn a_pane_has_one_place() {
    let (mut h, work, _) = two_sessions();
    let pane = h.shell_in(work);
    let key = h.session(work).arrangement.expect("arranged");
    let expected = h.reg.org().arrangement(&key).expect("kept").revision;
    let _ = h.judge(&Op::ArrangementReplace {
        owner: ArrangementOwner::Session(work),
        expected,
        groups: vec![tab(1, vec![local(1, pane)]), tab(2, vec![local(2, pane)])],
        slot_tabs: true,
    });
}

/// An ephemeral session ends with its last local pane even while it shows a
/// pane on another host, which is not a member.
#[test]
#[should_panic(expected = "broke [RemotePaneEndedWithSession]")]
fn an_ephemeral_session_lives_while_it_shows_a_remote_pane() {
    let (mut h, _, other) = two_sessions();
    let quick = h.create_session("quick", SessionLifetime::Ephemeral);
    let pane = h.session(quick).members[0];
    h.show(quick, vec![tab(1, vec![local(1, pane), remote(2)])]);
    let _ = h.judge(&h.moving(pane, other));
}
