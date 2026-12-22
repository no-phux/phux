//! Faults core has today, each reproduced here and expected to fail.
//!
//! A test here states the right behavior and is marked `#[should_panic]`, so
//! it passes while the fault exists and fails the moment it is fixed. Then
//! delete the attribute, move the test to its topic, and take its [`Fault`]
//! out of [`KNOWN`], so the random sequences start enforcing it.

use phux_core::{
    ArrangementOwner, CreatePlacement, EntryRef, EntryTarget, Group, Op, Refusal, ResourceKey,
    SessionKey, SessionLifetime, SourcePin, TerminateMode,
};

use crate::layout_steps::{document, split_evenly};
use crate::oracle::{Fault, faults};
use crate::support::{Harness, INSTANCE, shell};

/// What `invariants_hold_after_every_step` tolerates.
pub const KNOWN: &[Fault] = &[
    Fault::ChildLeftBehind,
    Fault::ChildMovedAlone,
    Fault::LockedTabMovedAway,
    Fault::LockedTabClosed,
    Fault::RemotePaneEndedWithSession,
];

fn remote(entry: u8) -> EntryRef {
    let host = "box".to_owned();
    EntryRef::new([entry; 16], EntryTarget::Satellite { host, id: 7 })
}

const fn local(entry: u8, resource: ResourceKey) -> EntryRef {
    EntryRef::member([entry; 16], resource)
}

fn tab(id: u8, slots: Vec<EntryRef>) -> Group {
    Group {
        id: [id; 16],
        name: None,
        tree: split_evenly(slots).expect("a slot"),
        locked: false,
    }
}

impl Harness {
    /// Write `tabs` as the layout of `s`.
    fn show(&mut self, s: SessionKey, tabs: Vec<Group>) {
        let key = self.session(s).arrangement.expect("arranged");
        let expected = self.reg.org().arrangement(&key).expect("kept").revision;
        self.run(Op::ArrangementReplace {
            owner: ArrangementOwner::Session(s),
            expected,
            groups: tabs,
            slot_tabs: true,
        })
        .expect("layout");
    }

    fn lock(&mut self, s: SessionKey, tab: u8) {
        self.run(Op::ArrangementLock {
            owner: ArrangementOwner::Session(s),
            group: [tab; 16],
            locked: true,
        })
        .expect("lock");
    }

    /// Run `op` and require that it broke no rule; a refusal breaks none.
    fn judge(&mut self, op: &Op) -> Result<(), Refusal> {
        let before = self.reg.org().clone();
        self.run(op.clone())?;
        let broken = faults(&before, self.reg.org(), &op.into());
        assert!(broken.is_empty(), "broke {broken:?}");
        Ok(())
    }

    fn moving(&self, resource: ResourceKey, to: SessionKey) -> Op {
        let from = self.resource(resource).session;
        Op::ResourceMoveMany {
            resources: vec![resource],
            sources: vec![SourcePin {
                session: from,
                expected: self.session(from).revision,
            }],
            to,
            to_expected: self.session(to).revision,
        }
    }

    fn terminating(&self, resource: ResourceKey) -> Op {
        Op::ResourceTerminate {
            resource,
            activation: self.resource(resource).activation.expect("launched").id,
            mode: TerminateMode::Graceful,
        }
    }
}

fn two_sessions() -> (Harness, SessionKey, SessionKey) {
    let mut h = Harness::new();
    let work = h.create_session("work", SessionLifetime::Persistent);
    let other = h.create_session("other", SessionLifetime::Persistent);
    (h, work, other)
}

/// Moving a terminal leaves the document its program publishes behind.
#[test]
#[should_panic(expected = "broke [ChildLeftBehind]")]
fn a_move_carries_bound_children() {
    let (mut h, work, other) = two_sessions();
    let terminal = h.shell_in(work);
    h.create_resource(work, document(terminal));
    h.judge(&h.moving(terminal, other)).expect("move");
}

/// The reverse: a bound child can be moved away from its parent. Refusing it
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

/// Ending the panes of a locked tab one at a time empties it: the second
/// close counts the first pane, which is already stopping, as staying.
#[test]
#[should_panic(expected = "broke [LockedTabClosed]")]
fn a_locked_tab_survives_repeated_terminates() {
    let (mut h, work, _) = two_sessions();
    let (left, right) = (h.shell_in(work), h.shell_in(work));
    h.show(work, vec![tab(1, vec![local(1, left), local(2, right)])]);
    h.lock(work, 1);
    h.judge(&h.terminating(left)).expect("one pane stays");
    let _ = h.judge(&h.terminating(right));
}

/// A locked tab that also shows a pane on another host refuses to close its
/// local pane, though the tab would stay.
#[test]
#[should_panic(expected = "the remote pane keeps the tab")]
fn a_remote_pane_keeps_a_locked_tab() {
    let (mut h, work, _) = two_sessions();
    let pane = h.shell_in(work);
    h.show(work, vec![tab(1, vec![local(1, pane), remote(2)])]);
    h.lock(work, 1);
    h.judge(&h.terminating(pane))
        .expect("the remote pane keeps the tab");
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
