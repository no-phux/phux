//! A locked tab is judged on what a change would leave in it.
use super::*;
use crate::layout_steps::document;
use crate::support::{local, remote, tab, two_sessions};

fn refused(result: Result<(), Refusal>) -> String {
    match result {
        Err(Refusal::InvalidArgument {
            field: "group",
            reason,
        }) => reason,
        other => panic!("a lock refusal, got {other:?}"),
    }
}

/// Ending the panes of a locked tab one at a time stops at the last: the one
/// already stopping no longer keeps the tab.
#[test]
fn a_locked_tab_survives_repeated_terminates() {
    let (mut h, work, _) = two_sessions();
    let (left, right) = (h.shell_in(work), h.shell_in(work));
    h.show(work, vec![tab(1, vec![local(1, left), local(2, right)])]);
    h.lock(work, 1);
    h.judge(&h.terminating(left)).expect("one pane stays");
    let reason = refused(h.judge(&h.terminating(right)));
    assert_eq!(reason, "tab :0 is locked; unlock it first");
    // The pane that is going can still be pushed, and its exit is no close.
    h.judge(&h.terminating(left)).expect("again");
    h.report(ended(left, exited())).expect("exit");
    refused(h.judge(&h.terminating(right)));
    h.report(ended(right, exited())).expect("a natural exit");
    let key = h.session(work).arrangement.expect("arranged");
    assert_eq!(h.reg.org().arrangement(&key).expect("kept").groups, []);
}

/// A pane kept after it stops keeps its tab, so the other one may go.
#[test]
fn a_retained_pane_keeps_a_locked_tab() {
    let (mut h, work, _) = two_sessions();
    let kept = h.create_resource(work, job());
    let pane = h.shell_in(work);
    h.show(work, vec![tab(1, vec![local(1, kept), local(2, pane)])]);
    h.lock(work, 1);
    h.judge(&h.terminating(kept)).expect("its record stays");
    h.judge(&h.terminating(pane)).expect("the kept pane stays");
}

#[test]
fn a_remote_pane_keeps_a_locked_tab() {
    let (mut h, work, _) = two_sessions();
    let pane = h.shell_in(work);
    h.show(work, vec![tab(1, vec![local(1, pane), remote(2)])]);
    h.lock(work, 1);
    h.judge(&h.terminating(pane))
        .expect("the remote pane stays");
}

/// A document alone in a locked tab closes with the terminal it is bound to,
/// wherever that terminal is.
#[test]
fn closing_a_parent_counts_what_is_bound_to_it() {
    let (mut h, work, _) = two_sessions();
    let terminal = h.shell_in(work);
    let child = h.create_resource(work, document(terminal));
    h.show(
        work,
        vec![
            tab(1, vec![local(1, terminal)]),
            tab(2, vec![local(2, child)]),
        ],
    );
    h.lock(work, 2);
    refused(h.judge(&h.terminating(terminal)));
}

/// A layout write may not leave a locked tab only a pane that is stopping.
#[test]
fn a_replace_cannot_leave_a_locked_tab_to_a_stopping_pane() {
    let (mut h, work, _) = two_sessions();
    let (going, staying) = (h.shell_in(work), h.shell_in(work));
    let both = vec![local(1, going), local(2, staying)];
    h.show(work, vec![tab(1, both)]);
    h.lock(work, 1);
    h.judge(&h.terminating(going)).expect("one pane stays");
    let write = |h: &Harness, groups| {
        let key = h.session(work).arrangement.expect("arranged");
        Op::ArrangementReplace {
            owner: ArrangementOwner::Session(work),
            expected: h.reg.org().arrangement(&key).expect("kept").revision,
            groups,
            slot_tabs: true,
        }
    };
    let apart = vec![
        tab(1, vec![local(1, going)]),
        tab(2, vec![local(2, staying)]),
    ];
    refused(h.judge(&write(&h, apart)));
    // Dropping the pane that is going is fine.
    h.judge(&write(&h, vec![tab(1, vec![local(2, staying)])]))
        .expect("the pane that stays keeps it");
}

/// Moving the last pane that keeps a locked tab is refused whole, a batch
/// included; a pane with company may go.
#[test]
fn a_move_cannot_empty_a_locked_tab() {
    let (mut h, work, other) = two_sessions();
    let [one, two, loose] = [(); 3].map(|()| h.shell_in(work));
    h.show(work, vec![tab(1, vec![local(1, one), local(2, two)])]);
    h.lock(work, 1);
    let all = Op::ResourceMoveMany {
        resources: vec![loose, one, two],
        sources: vec![SourcePin {
            session: work,
            expected: h.session(work).revision,
        }],
        to: other,
        to_expected: h.session(other).revision,
    };
    refused(h.judge(&all));
    h.judge(&h.moving(one, other))
        .expect("the other pane stays");
    refused(h.judge(&h.moving(two, other)));
    h.judge(&h.moving(two, work))
        .expect("staying put is no move");
}

/// Undoing a move is a move: a tab locked around the pane since stays.
#[test]
fn undoing_a_move_cannot_empty_a_locked_tab() {
    let (mut h, work, other) = two_sessions();
    let pane = h.shell_in(work);
    let moved = h.move_resource(pane, work, other).expect("move");
    h.show(other, vec![tab(1, vec![local(1, pane)])]);
    h.lock(other, 1);
    refused(h.undo(moved.operation).map(drop));
}
