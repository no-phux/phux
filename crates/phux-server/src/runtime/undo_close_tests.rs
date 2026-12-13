use phux_core::arrangement::{Arrangement, EntryRef, Group, LayoutNode, SplitDir};
use phux_core::keys::{ArrangementKey, Revision};
use phux_core::{ArrangementOwner, ResourceKey, SessionKey};

use super::{hold, reopen, restore, shown};
use crate::state::ServerState;

fn key(n: u8) -> ResourceKey {
    ResourceKey::from_bytes([n; 16])
}

fn leaf(n: u8) -> LayoutNode<EntryRef> {
    LayoutNode::Leaf(EntryRef::member([n + 100; 16], key(n)))
}

fn split(left: LayoutNode<EntryRef>, right: LayoutNode<EntryRef>) -> LayoutNode<EntryRef> {
    LayoutNode::Split {
        dir: SplitDir::Vertical,
        ratio: 0.3,
        left: Box::new(left),
        right: Box::new(right),
    }
}

fn group(id: u8, tree: LayoutNode<EntryRef>) -> Group {
    Group {
        id: [id; 16],
        name: None,
        tree,
        locked: false,
    }
}

fn arrangement(groups: Vec<Group>) -> Arrangement {
    Arrangement {
        key: ArrangementKey::from_bytes([9; 16]),
        owner: ArrangementOwner::Session(SessionKey::from_bytes([8; 16])),
        groups,
        revision: Revision::FIRST,
    }
}

fn pruned(groups: &[Group], gone: u8) -> Arrangement {
    let mut a = arrangement(groups.to_vec());
    a.prune(key(gone));
    a
}

/// A pane closed out of a split comes back into the same split, ratio
/// and all, while the rest of the tab is as it was.
#[test]
fn a_pane_returns_to_its_place_in_the_split() {
    let before = vec![group(1, leaf(1)), group(2, split(leaf(2), leaf(3)))];
    let current = pruned(&before, 3);
    assert_eq!(current.groups[1].tree, leaf(2));
    assert_eq!(restore(&current, &before, &[key(3)]), before);
}

/// A whole tab comes back at its old place among the tabs.
#[test]
fn a_tab_returns_at_its_index() {
    let before = vec![
        group(1, leaf(1)),
        group(2, split(leaf(2), leaf(3))),
        group(3, leaf(4)),
    ];
    let mut current = pruned(&before, 2);
    current.prune(key(3));
    assert_eq!(current.groups.len(), 2);
    assert_eq!(restore(&current, &before, &[key(2), key(3)]), before);
}

/// When the tab changed meanwhile, the pane comes back beside what it
/// shows now instead of overwriting it; a pane that ended stays gone.
#[test]
fn a_changed_tab_takes_the_pane_beside_it() {
    let before = vec![group(2, split(leaf(2), leaf(3)))];
    let mut current = pruned(&before, 3);
    current.groups[0].tree = split(leaf(2), leaf(5));
    let groups = restore(&current, &before, &[key(3)]);
    assert_eq!(shown(&groups[0]), vec![key(2), key(3), key(5)]);
    let gone = restore(&current, &before, &[]);
    assert_eq!(gone, current.groups);
}

/// Holding a session's only pane takes it out of the layout and keeps it a
/// member; reopening puts the layout back and names the pane to show.
#[test]
fn hold_then_reopen_round_trips_the_layout() {
    let mut state = ServerState::new();
    let (session, pane) = state.seed_session("main");
    let session = state.registry().session_key(session).unwrap();
    let wire = state.idspace.intern_resource(pane);
    let before = super::arrangement(&state, session).unwrap().groups;

    hold(&mut state, std::slice::from_ref(&wire), false).expect("held");
    assert!(
        super::arrangement(&state, session)
            .unwrap()
            .groups
            .is_empty()
    );
    assert_eq!(state.org().session(&session).unwrap().members.len(), 1);

    assert_eq!(reopen(&mut state, &[]).expect("reopened"), wire);
    assert_eq!(super::arrangement(&state, session).unwrap().groups, before);
    assert!(
        reopen(&mut state, &[]).is_err(),
        "nothing is left to reopen"
    );
}

/// Closing a terminal that is already held (a second Close on a tab whose
/// layout edit hasn't landed yet, or one of its panes) leaves it with its
/// first close. Undo then puts the whole tab back, and no timer is left
/// to end it a minute later.
#[test]
fn closing_a_held_terminal_again_keeps_undo_whole() -> Result<(), String> {
    let mut state = ServerState::new();
    let (session, first) = state.seed_session("main");
    let second = state.add_pane_to_session(session).ok_or("second pane")?;
    let session = state.registry().session_key(session).ok_or("session key")?;
    let first = state.idspace.intern_resource(first);
    let second = state.idspace.intern_resource(second);
    let layout = |s: &ServerState| super::arrangement(s, session).map(|a| a.groups);
    let before = layout(&state);

    let tab = [first.clone(), second];
    hold(&mut state, &tab, false).map_err(|e| format!("{e:?}"))?;
    let again = hold(&mut state, std::slice::from_ref(&first), false);
    assert_eq!(
        again.map_err(|e| format!("{e:?}"))?,
        None,
        "nothing new held"
    );

    let shown = reopen(&mut state, std::slice::from_ref(&first));
    assert_eq!(shown.map_err(|e| format!("{e:?}"))?, first);
    assert_eq!(layout(&state), before, "the whole tab is back");
    assert!(
        reopen(&mut state, &[]).is_err(),
        "no close is left whose timer could end it"
    );
    Ok(())
}
