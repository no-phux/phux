use phux_core::arrangement::{Arrangement, EntryRef, Group, LayoutNode, SplitDir};
use phux_core::keys::{ArrangementKey, Revision};
use phux_core::{ArrangementOwner, ResourceKey, SessionKey};

use super::{expire, reopen, restore, shown};
use crate::state::{ClientId, ServerState, SharedState};

fn hold(
    s: &mut ServerState,
    ids: &[phux_protocol::ids::ResourceId],
    end_session: bool,
) -> Result<Option<u64>, phux_protocol::wire::frame::CommandResult> {
    super::hold(
        s,
        ClientId(7),
        ids,
        end_session,
        tokio::time::Instant::now(),
    )
}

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

/// When a closed pane's old tab disappears because its former sibling moved
/// into another tab, restoring the closed pane must bring back only the
/// returning pane without duplicating the moved sibling's entry id.
#[test]
fn restore_of_gone_group_does_not_duplicate_moved_sibling() -> Result<(), String> {
    let before = vec![group(1, split(leaf(1), leaf(2))), group(2, leaf(3))];
    // Pane 1 was held-closed, then pane 2 moved into group 2 (dropping group 1).
    let current = arrangement(vec![group(2, split(leaf(3), leaf(2)))]);
    let groups = restore(&current, &before, &[key(1)]);
    assert_eq!(groups.len(), 2);
    assert_eq!(shown(&groups[0]), vec![key(1)]);
    assert_eq!(shown(&groups[1]), vec![key(2), key(3)]);
    let restored = arrangement(groups);
    restored
        .validate(&[key(1), key(2), key(3)])
        .map_err(|err| format!("invalid restored arrangement: {err:?}"))
}

/// Escalating an already-held pane close to a session kill (`end_session = true`)
/// preserves the session-kill intent on the existing hold so expiry still ends
/// the session.
#[test]
fn end_session_escalates_already_held_panes() -> Result<(), String> {
    let mut state = ServerState::new();
    let (session, pane) = state.seed_session("main");
    let _session = state.registry().session_key(session).ok_or("session key")?;
    let wire = state.idspace.intern_resource(pane);

    hold(&mut state, std::slice::from_ref(&wire), false).map_err(|e| format!("{e:?}"))?;
    assert!(!state.held_closes_mut().closes[0].end_session);

    let second =
        hold(&mut state, std::slice::from_ref(&wire), true).map_err(|e| format!("{e:?}"))?;
    assert_eq!(second, None);
    assert!(
        state.held_closes_mut().closes[0].end_session,
        "existing hold must escalate to end_session"
    );
    Ok(())
}

/// A held session's end reaches that session only: a pane moved during the
/// grace into another persistent session doesn't take that one down too.
#[tokio::test(flavor = "current_thread")]
async fn ending_a_held_session_spares_the_one_a_pane_moved_to() {
    crate::runtime::test_support::local(async {
        let state = SharedState::new();
        let owner = phux_core::Actor::owner();
        let (seq, ended, other) = state.with_mut(|s| {
            let (ended, stays) = s.seed_session("ended");
            let (other, moves) = s.seed_session("other");
            for name in ["ended", "other"] {
                s.set_session_keep_empty(name, true, &owner);
            }
            assert_eq!(s.move_resource_to(moves, ended, &owner), Ok(()));
            let wires = [stays, moves].map(|pane| s.idspace.intern_resource(pane));
            let held = hold(s, &wires, true);
            assert!(matches!(held, Ok(Some(_))), "a new close: {held:?}");
            assert_eq!(s.move_resource_to(moves, other, &owner), Ok(()));
            (held.ok().flatten().unwrap_or_default(), ended, other)
        });
        assert!(expire(&state, seq, &tokio_util::sync::CancellationToken::new()).is_ok());
        state.with(|s| {
            assert!(s.registry().session(ended).is_none(), "the held one ends");
            assert!(s.registry().session(other).is_some(), "the other stays");
        });
    })
    .await;
}

/// Undo reopens the newest close that still has a pane to bring back: one
/// whose pane has exited, or was put back by hand, does not hide the one
/// before it.
#[test]
fn undo_skips_a_close_with_nothing_left_to_bring_back() {
    assert_eq!(undo_past_a_close_that_is_moot(true), Some((true, 1)));
    assert_eq!(undo_past_a_close_that_is_moot(false), Some((true, 2)));
}

/// Close two panes, then let the second exit or place it again. Returns
/// whether an undo names the first, and how many panes are shown after it.
fn undo_past_a_close_that_is_moot(exits: bool) -> Option<(bool, usize)> {
    let mut state = ServerState::new();
    let (id, first) = state.seed_session("main");
    let second = state.add_pane_to_session(id)?;
    let session = state.registry().session_key(id)?;
    let wires = [first, second].map(|pane| state.idspace.intern_resource(pane));
    for wire in &wires {
        hold(&mut state, std::slice::from_ref(wire), false).ok()?;
    }
    if exits {
        let _ = state.reap_resource(second);
    } else {
        let now = super::arrangement(&state, session)?;
        let entry = EntryRef::member([77; 16], state.registry().resource_key(second)?);
        let back = vec![group(7, LayoutNode::Leaf(entry))];
        super::replace(&mut state, session, now.revision, back).ok()?;
    }
    let reopened = reopen(&mut state, &[]).ok()?;
    let shown = super::placed(&state, session);
    Some((reopened == wires[0], shown.len()))
}

/// The pane someone typed in last stops being the session's current one when
/// it is closed, so a command that names only the session goes to one still
/// on screen, or at least still open. Undo makes it current again.
#[test]
fn a_closed_pane_is_no_longer_the_current_one() {
    assert_eq!(current_before_and_after_undo(true), Some([1, 0]));
    assert_eq!(current_before_and_after_undo(false), Some([1, 0]));
}

/// Which of two panes the session offers once the first is closed, and once
/// it is reopened; the second is `placed` in the layout or not.
fn current_before_and_after_undo(placed: bool) -> Option<[usize; 2]> {
    let mut state = ServerState::new();
    let (id, first) = state.seed_session("main");
    let second = state.add_pane_to_session(id)?;
    let session = state.registry().session_key(id)?;
    let mut tabs = Vec::new();
    for (n, pane) in [(1, first), (2, second)] {
        let entry = EntryRef::member([n; 16], state.registry().resource_key(pane)?);
        tabs.push(group(n, LayoutNode::Leaf(entry)));
    }
    tabs.truncate(1 + usize::from(placed));
    let revision = super::arrangement(&state, session)?.revision;
    super::replace(&mut state, session, revision, tabs).ok()?;
    let _ = state.registry_mut().set_recent(id, Some(first));
    let wire = state.idspace.intern_resource(first);
    let other = state.idspace.intern_resource(second);
    let current = |state: &mut ServerState| {
        let snapshot = state.build_session_snapshot(id)?;
        let core = state.active_resource_of_session(id)?;
        let listed = snapshot.windows.first()?.active_resource.clone()?;
        let same = (core == first) == (listed == wire);
        same.then_some(usize::from(listed == other))
    };
    let before = current(&mut state)?;
    hold(&mut state, std::slice::from_ref(&wire), false).ok()?;
    let closed = current(&mut state)?;
    reopen(&mut state, &[]).ok()?;
    (before == 0).then_some([closed, current(&mut state)?])
}
