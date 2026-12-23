//! A slot's chosen tab is the window's, a session at a time.
use super::*;
use phux_client_core::layout::{Group, LayoutNode, LayoutState, Slot, SplitDir};

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

fn key(n: u8) -> SessionKey {
    let Some(key) = SessionKey::new([n; 16]) else {
        panic!("a nonzero key")
    };
    key
}

/// Terminal `left` beside a slot of `tabs`, the first showing by default.
fn doc(left: u32, tabs: &[u32]) -> ArrangementDoc {
    let strip: Vec<_> = tabs.iter().copied().map(id).collect();
    ArrangementDoc {
        groups: vec![Group::with_id(
            [1; 16],
            "group".into(),
            LayoutState {
                tree: Some(LayoutNode::Split {
                    dir: SplitDir::Horizontal,
                    ratio: 0.5,
                    left: Box::new(LayoutNode::Leaf(id(left))),
                    right: Box::new(LayoutNode::Leaf(strip[0].clone())),
                }),
                ..LayoutState::default()
            },
        )],
        slots: vec![Slot {
            strip,
            default: 0,
            shown: 0,
        }],
        ..ArrangementDoc::default()
    }
}

/// What a fresh read of `stored` shows in its slot for `session`.
fn showing(choice: &SlotChoice, session: SessionKey, stored: &ArrangementDoc) -> ResourceId {
    let mut read = stored.clone();
    choice.show(session, &mut read);
    read.slots[0].showing().clone()
}

#[test]
fn laying_out_another_session_keeps_the_first_sessions_chosen_tab() {
    let (home, away) = (doc(1, &[2, 3]), doc(7, &[8, 9]));
    let mut choice = SlotChoice::default();
    choice.choose(key(1), &mut home.clone(), &id(3));
    assert_eq!(showing(&choice, key(1), &home), id(3));
    // The other session's document holds none of the first one's tabs.
    choice.choose(key(2), &mut away.clone(), &id(7));
    choice.choose(key(2), &mut away.clone(), &id(9));
    assert_eq!(showing(&choice, key(2), &away), id(9));
    assert_eq!(showing(&choice, key(1), &home), id(3), "home as it was");
    assert_eq!(showing(&choice, key(1), &away), id(8), "and only at home");
    // Back home with the keyboard outside the slot: the choice stands.
    let mut read = home;
    choice.choose(key(1), &mut read, &id(1));
    assert_eq!(read.slots[0].showing(), &id(3));
}

#[test]
fn a_slot_that_is_gone_takes_its_choice_and_leaves_no_empty_entry() {
    let home = doc(1, &[2, 3]);
    let mut choice = SlotChoice::default();
    choice.choose(key(1), &mut home.clone(), &id(3));
    let mut slotless = home.clone();
    slotless.slots.clear();
    choice.choose(key(1), &mut slotless, &id(1));
    assert!(choice.by_session.is_empty());
    assert_eq!(showing(&choice, key(1), &home), id(2), "the stored default");
}

#[test]
fn a_departed_sessions_choices_are_dropped() {
    let (home, away) = (doc(1, &[2, 3]), doc(7, &[8, 9]));
    let mut choice = SlotChoice::default();
    choice.choose(key(1), &mut home.clone(), &id(3));
    choice.choose(key(2), &mut away.clone(), &id(9));
    choice.forget_departed(|session| *session == key(1));
    assert_eq!(showing(&choice, key(1), &home), id(3));
    assert_eq!(showing(&choice, key(2), &away), id(8));
    assert_eq!(choice.by_session.len(), 1);
}
