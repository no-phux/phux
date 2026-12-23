//! The slot tab keys: `next-split-tab` and `previous-split-tab` switch what
//! this client shows of the focused slot and write nothing.

use crate::layout::{ArrangementDoc, Slot, leaves};

use super::args::bare_action;
use super::test_support::*;

/// Pane 1 beside a slot showing 2, with tabs 3 and 4; focus on the slot.
fn slotted() -> ArrangementDoc {
    let mut doc = two_pane_workspace();
    doc.slots.push(Slot {
        strip: vec![tid(2), tid(3), tid(4)],
        default: 0,
        shown: 0,
    });
    doc.groups[0].state.focus = Some(tid(2));
    doc
}

fn shown(doc: &ArrangementDoc) -> Vec<phux_protocol::ResourceId> {
    leaves(doc.groups[0].state.tree.as_ref().expect("a tree"))
}

#[test]
fn the_keys_switch_the_focused_slots_tab_and_write_nothing() {
    let mut f = fx(slotted());
    let effects = f.run(&bare_action("next-split-tab"));
    assert!(
        effects.layout_mutated && !effects.set_metadata,
        "client-local"
    );
    assert_eq!(effects.set_focus, Some(tid(3)));
    assert_eq!(shown(&f.workspace), [tid(1), tid(3)]);
    let effects = f.run(&bare_action("previous-split-tab"));
    assert_eq!(effects.set_focus, Some(tid(2)));
    assert_eq!(shown(&f.workspace), [tid(1), tid(2)]);
}

#[test]
fn a_pane_outside_a_slot_bells() {
    let mut f = fx(two_pane_workspace());
    let effects = f.run(&bare_action("next-split-tab"));
    assert!(effects.bell && !effects.layout_mutated);
}

/// The confirm counts, and the commit ends, the panes behind the shown one.
#[test]
fn closing_a_tab_closes_stacked_panes() {
    let mut f = fx(slotted());
    f.run(&bare_action("close-tab"));
    let crate::render::overlay::OverlayOutcome::RunAction(commit) = f.overlays.handle_key(
        &crate::test_util::press(phux_protocol::input::key::PhysicalKey::Y),
    ) else {
        panic!("explicit confirmation commits");
    };
    let effects = f.run(&commit);
    let mut ended: Vec<_> = effects.expected_closes;
    ended.sort();
    assert_eq!(ended, [tid(1), tid(2), tid(3), tid(4)]);
}

/// Hiding the shown pane of a stack brings up the next one; the panes behind
/// it keep their place.
#[test]
fn closing_the_shown_view_of_a_stack_keeps_the_others() {
    let mut f = fx(slotted());
    let effects = f.run(&bare_action("close-view"));
    assert_eq!(shown(&f.workspace), [tid(1), tid(3)]);
    assert_eq!(effects.set_focus, Some(tid(3)));
    assert_eq!(f.workspace.group_of(&tid(4)), Some(0));
    assert_eq!(f.workspace.group_of(&tid(2)), None);
}

/// A locked tab refuses to lose its last pane, and only that: a stack still
/// holding others is not the last.
#[test]
fn a_locked_tab_lets_one_pane_of_a_stack_close() {
    let mut doc = ArrangementDoc::single(tid(2));
    doc.slots.push(Slot {
        strip: vec![tid(2), tid(3)],
        default: 0,
        shown: 0,
    });
    doc.groups[0].locked = true;
    let mut f = fx(doc);
    f.run(&bare_action("kill-pane"));
    let asked = f.overlays.handle_key(&crate::test_util::press(
        phux_protocol::input::key::PhysicalKey::Y,
    ));
    assert!(matches!(
        asked,
        crate::render::overlay::OverlayOutcome::RunAction(_)
    ));
}

/// A pane behind another in a stack has a view already: `reopen-views` does
/// not give it a second one.
#[test]
fn reopening_views_leaves_stacked_panes_in_their_stack() {
    let mut f = fx(slotted());
    f.session_members = [1, 2, 3, 4].map(tid).into();
    let effects = f.run(&bare_action("reopen-views"));
    assert!(effects.bell);
    assert_eq!(f.workspace.groups.len(), 1);
}
