//! Redoing one client's edit on another client's.

use super::*;
use crate::layout::{RebaseConflict, Slot, rebase};

/// Tabs `a`..: one pane each, 1, 2, 3.
fn tabs(count: u32) -> ArrangementDoc {
    let mut doc = ArrangementDoc::new();
    for n in 1..=count {
        doc.add_group(format!("tab {n}"), t(n));
    }
    doc.active = 0;
    doc
}

fn names(doc: &ArrangementDoc) -> Vec<&str> {
    doc.groups.iter().map(|group| group.name.as_str()).collect()
}

fn alive(_: &ResourceId) -> bool {
    false
}

fn edited(base: &ArrangementDoc, edit: impl FnOnce(&mut ArrangementDoc)) -> ArrangementDoc {
    let mut doc = base.clone();
    edit(&mut doc);
    doc
}

/// Pane `new` beside the only pane of tab `at`.
fn split(doc: &mut ArrangementDoc, at: usize, new: u32) {
    let state = &mut doc.groups[at].state;
    state.tree = (state.tree.as_ref())
        .and_then(|tree| split_at(tree, tree.first_leaf(), &t(new), SplitDir::Vertical, 0.5).ok());
}

fn stack(doc: &mut ArrangementDoc, panes: &[u32]) {
    doc.slots.push(Slot {
        strip: panes.iter().copied().map(t).collect(),
        default: 0,
        shown: 0,
    });
}

#[test]
fn an_edit_keeps_what_a_peer_did_to_other_tabs() -> Result<(), RebaseConflict> {
    let base = tabs(3);
    let ours = edited(&base, |doc| doc.groups[0].rename("mine".to_owned()));
    let theirs = edited(&base, |doc| {
        doc.add_group("theirs".to_owned(), t(9));
        split(doc, 1, 8);
        doc.remove_pane(&t(3));
    });
    let merged = rebase(&base, &ours, &theirs, alive)?;
    assert_eq!(names(&merged), ["mine", "tab 2", "theirs"]);
    assert_eq!(merged.panes(), [t(1), t(2), t(8), t(9)]);
    Ok(())
}

/// A rename and a split of one tab are two different edits of it.
#[test]
fn a_rename_and_a_layout_change_of_one_tab_both_apply() -> Result<(), RebaseConflict> {
    let base = tabs(1);
    let ours = edited(&base, |doc| doc.groups[0].rename("mine".to_owned()));
    let theirs = edited(&base, |doc| split(doc, 0, 8));
    let expected = edited(&theirs, |doc| doc.groups[0].rename("mine".to_owned()));
    assert_eq!(
        rebase(&base, &ours, &theirs, alive)?.groups,
        expected.groups
    );
    assert_eq!(
        rebase(&base, &theirs, &ours, alive)?.groups,
        expected.groups
    );
    Ok(())
}

/// Both clients split, or stack onto, one tab: every new pane goes in.
#[test]
fn new_panes_both_add_to_one_tab_all_go_in() -> Result<(), RebaseConflict> {
    let mut base = tabs(2);
    stack(&mut base, &[2, 5]);
    let ours = edited(&base, |doc| {
        split(doc, 0, 8);
        split(doc, 0, 9);
        let _ = doc.add_tab(&t(10), &t(2));
    });
    let theirs = edited(&base, |doc| {
        split(doc, 0, 11);
        let _ = doc.add_tab(&t(12), &t(5));
    });
    let merged = rebase(&base, &ours, &theirs, alive)?;
    let mut panes = merged.panes();
    panes.sort();
    assert_eq!(panes, [1, 2, 5, 8, 9, 10, 11, 12].map(t));
    assert_eq!(merged.groups.len(), 2);
    // The pane it was split from is gone: there is nowhere to put it back.
    let closed = edited(&base, |doc| {
        doc.remove_pane(&t(1));
    });
    assert!(rebase(&base, &ours, &closed, alive).is_err());
    Ok(())
}

#[test]
fn two_edits_of_one_thing_conflict() {
    let base = tabs(2);
    let conflict =
        |ours: ArrangementDoc, theirs: ArrangementDoc| rebase(&base, &ours, &theirs, alive).err();
    let tab = |name: &str| Some(RebaseConflict::Tab(format!("{name:?}")));
    let with = |edit: fn(&mut ArrangementDoc)| edited(&base, edit);
    // A tab nobody named goes by the number the bar shows, from 0.
    let numbered = edited(&base, |doc| {
        doc.add_unnamed_group(t(7));
        split(doc, 2, 9);
    });
    let resized = |to: f32| {
        edited(&numbered, |doc| {
            if let Some(LayoutNode::Split { ratio, .. }) = &mut doc.groups[2].state.tree {
                *ratio = to;
            }
        })
    };
    assert_eq!(
        rebase(&numbered, &resized(0.3), &resized(0.4), alive),
        Err(RebaseConflict::Tab("2".to_owned()))
    );
    assert_eq!(
        conflict(
            with(|doc| doc.groups[1].rename("a".to_owned())),
            with(|doc| doc.groups[1].rename("b".to_owned()))
        ),
        tab("b")
    );
    // Closing a tab the peer just put a pane in would strand that pane.
    assert_eq!(
        conflict(
            with(|doc| {
                doc.remove_pane(&t(1));
            }),
            with(|doc| split(doc, 0, 9))
        ),
        tab("tab 1")
    );
    // Both placed the same new pane, in different places.
    assert_eq!(
        conflict(with(|doc| split(doc, 0, 9)), with(|doc| split(doc, 1, 9))),
        Some(RebaseConflict::Pane(t(9)))
    );
}

#[test]
fn a_reorder_keeps_tabs_the_other_side_added() -> Result<(), RebaseConflict> {
    let base = tabs(3);
    let ours = edited(&base, |doc| {
        doc.move_group(2, 0);
    });
    let theirs = edited(&base, |doc| doc.add_group("new".to_owned(), t(9)));
    let order = ["tab 3", "tab 1", "tab 2", "new"];
    assert_eq!(names(&rebase(&base, &ours, &theirs, alive)?), order);
    assert_eq!(names(&rebase(&base, &theirs, &ours, alive)?), order);
    let other = edited(&base, |doc| {
        doc.move_group(1, 0);
    });
    assert_eq!(
        rebase(&base, &ours, &other, alive),
        Err(RebaseConflict::Order)
    );
    Ok(())
}

/// A pane ended: the server took it out, and so did this client. That is one
/// change, not two, and a peer's tab added meanwhile stays.
#[test]
fn a_pane_that_ended_is_no_second_edit() -> Result<(), RebaseConflict> {
    let mut base = tabs(2);
    split(&mut base, 0, 8);
    stack(&mut base, &[2, 7]);
    let ours = edited(&base, |doc| {
        doc.remove_pane(&t(1));
    });
    let theirs = edited(&base, |doc| {
        for pane in [1, 8, 2] {
            doc.remove_pane(&t(pane));
        }
        doc.add_group("theirs".to_owned(), t(9));
    });
    let gone = |pane: &ResourceId| [t(1), t(8), t(2)].contains(pane);
    let merged = rebase(&base, &ours, &theirs, gone)?;
    assert_eq!(merged.groups, theirs.groups);
    assert_eq!(merged.panes(), [t(7), t(9)]);
    Ok(())
}

/// Both gave the same pane a tab of its own: one tab is enough.
#[test]
fn a_tab_the_peer_already_made_is_not_made_twice() -> Result<(), RebaseConflict> {
    let base = tabs(1);
    let ours = edited(&base, |doc| doc.add_group("2".to_owned(), t(9)));
    let theirs = edited(&base, |doc| doc.add_group("2".to_owned(), t(9)));
    let merged = rebase(&base, &ours, &theirs, alive)?;
    assert_eq!(merged.groups, theirs.groups);
    Ok(())
}

/// A pane moved to a new tab is not one the peer placed: it moves.
#[test]
fn a_pane_broken_out_into_its_own_tab_is_kept() -> Result<(), RebaseConflict> {
    let mut base = tabs(2);
    split(&mut base, 0, 8);
    let ours = edited(&base, |doc| {
        doc.remove_pane(&t(8));
        doc.add_group("out".to_owned(), t(8));
    });
    let theirs = edited(&base, |doc| doc.add_group("new".to_owned(), t(9)));
    let merged = rebase(&base, &ours, &theirs, alive)?;
    assert_eq!(merged.panes(), [t(1), t(2), t(9), t(8)]);
    // The same pane, moved by both to different places.
    let other = edited(&base, |doc| {
        doc.remove_pane(&t(8));
        split(doc, 1, 8);
    });
    assert_eq!(
        rebase(&base, &ours, &other, alive),
        Err(RebaseConflict::Pane(t(8)))
    );
    Ok(())
}

/// Which pane of a stack shows is each client's own, so it is no edit; the
/// stored default and the panes in it are.
#[test]
fn showing_another_stacked_pane_is_no_edit() -> Result<(), RebaseConflict> {
    let mut base = tabs(1);
    stack(&mut base, &[1, 5, 6]);
    let ours = edited(&base, |doc| {
        doc.show_tab(&t(6));
    });
    let theirs = edited(&base, |doc| {
        doc.step_default(&t(1), 1);
        doc.drop_tab(&t(6));
    });
    let merged = rebase(&base, &ours, &theirs, alive)?;
    assert_eq!(merged.slots, theirs.slots);
    Ok(())
}

proptest! {
    /// Redone on an untouched arrangement an edit is itself, and an untouched
    /// copy never changes what the other side did.
    #[test]
    fn one_sided_edits_apply_whole(moves in proptest::collection::vec((0usize..4, 0usize..4), 0..4), close in 0u32..5) {
        let base = tabs(4);
        let ours = edited(&base, |doc| {
            for (from, to) in moves {
                doc.move_group(from, to);
            }
            doc.remove_pane(&t(close));
        });
        let forward = rebase(&base, &ours, &base, alive).map(|doc| doc.groups);
        prop_assert_eq!(forward, Ok(ours.groups.clone()));
        let backward = rebase(&base, &base, &ours, alive).map(|doc| doc.groups);
        prop_assert_eq!(backward, Ok(ours.groups));
    }

    /// Two clients edit one copy at random. Either the edits conflict, or
    /// every pane has one place and none that a side still held is lost.
    #[test]
    fn two_random_edits_lose_and_repeat_no_pane(
        ours in proptest::collection::vec(any_edit(), 1..5),
        theirs in proptest::collection::vec(any_edit(), 1..5),
    ) {
        let base = edited(&tabs(3), |doc| {
            split(doc, 0, 4);
            stack(doc, &[2, 5]);
        });
        let apply = |edits: &[Edit]| edited(&base, |doc| edits.iter().for_each(|edit| edit.apply(doc)));
        let (ours, theirs) = (apply(&ours), apply(&theirs));
        if let Ok(merged) = rebase(&base, &ours, &theirs, alive) {
            let mut panes = merged.panes();
            let count = panes.len();
            panes.sort();
            panes.dedup();
            prop_assert_eq!(panes.len(), count, "a pane twice: {:?}", merged);
            for (side, other) in [(&ours, &theirs), (&theirs, &ours)] {
                for pane in side.panes() {
                    let removed = base.group_of(&pane).is_some() && other.group_of(&pane).is_none();
                    prop_assert!(removed || panes.contains(&pane), "{:?} lost: {:?}", pane, merged);
                }
            }
        }
    }
}

/// One edit a client makes: a mutation, a rename, a move, or a pane closed
/// or given its own tab.
#[derive(Debug, Clone)]
enum Edit {
    Split(usize, u32),
    Rename(usize, String),
    Reorder(usize, usize),
    Close(u32),
    BreakOut(u32),
    Stack(u32, u32),
}

fn any_edit() -> impl Strategy<Value = Edit> {
    prop_oneof![
        (0usize..3, 6u32..9).prop_map(|(at, new)| Edit::Split(at, new)),
        (0usize..3, "[ab]").prop_map(|(at, name)| Edit::Rename(at, name)),
        (0usize..3, 0usize..3).prop_map(|(from, to)| Edit::Reorder(from, to)),
        (1u32..6).prop_map(Edit::Close),
        (1u32..9).prop_map(Edit::BreakOut),
        (1u32..9, 1u32..6).prop_map(|(pane, to)| Edit::Stack(pane, to)),
    ]
}

impl Edit {
    fn apply(&self, doc: &mut ArrangementDoc) {
        match self {
            Self::Split(at, new) if *at < doc.groups.len() && doc.group_of(&t(*new)).is_none() => {
                split(doc, *at, *new);
            }
            Self::Rename(at, name) => {
                if let Some(group) = doc.groups.get_mut(*at) {
                    group.rename(name.clone());
                }
            }
            Self::Reorder(from, to) => {
                doc.move_group(*from, *to);
            }
            Self::Close(pane) => {
                doc.remove_pane(&t(*pane));
            }
            Self::BreakOut(pane) => {
                doc.remove_pane(&t(*pane));
                doc.add_group("out".to_owned(), t(*pane));
            }
            Self::Stack(pane, to) => {
                let _ = doc.add_tab(&t(*pane), &t(*to));
            }
            Self::Split(..) => {}
        }
    }
}
