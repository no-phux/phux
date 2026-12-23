//! Faults core has today, each reproduced here and expected to fail.
//!
//! A test here states the right behavior and is marked `#[should_panic]`, so
//! it passes while the fault exists and fails the moment it is fixed. Then
//! delete the attribute, move the test to its topic, and take its [`Fault`]
//! out of [`KNOWN`], so the random sequences start enforcing it.

use phux_core::{ArrangementOwner, Op, SessionLifetime};

use crate::layout_steps::document;
use crate::oracle::Fault;
use crate::support::{local, remote, tab, two_sessions};

/// What `invariants_hold_after_every_step` tolerates.
pub const KNOWN: &[Fault] = &[Fault::ChildMovedAlone, Fault::RemotePaneEndedWithSession];

/// A bound child can be moved away from its parent. Refusing it takes
/// away something people can do today, so it is the owner's call.
#[test]
#[should_panic(expected = "broke [ChildMovedAlone]")]
fn a_bound_child_cannot_leave_its_parent() {
    let (mut h, work, other) = two_sessions();
    let terminal = h.shell_in(work);
    let child = h.create_resource(work, document(terminal));
    let _ = h.judge(&h.moving(child, other));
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
/// pane on another host, which is not a member. Released servers refuse to
/// open a store with an empty ephemeral session, so this waits until remote
/// panes are members.
#[test]
#[should_panic(expected = "broke [RemotePaneEndedWithSession]")]
fn an_ephemeral_session_lives_while_it_shows_a_remote_pane() {
    let (mut h, _, other) = two_sessions();
    let quick = h.create_session("quick", SessionLifetime::Ephemeral);
    let pane = h.session(quick).members[0];
    h.show(quick, vec![tab(1, vec![local(1, pane), remote(2)])]);
    let _ = h.judge(&h.moving(pane, other));
}
