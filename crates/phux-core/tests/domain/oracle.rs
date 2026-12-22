//! What a committed command may do to panes it did not name, judged by
//! comparing the organization before and after it.
//!
//! [`Org::check_invariants`] says whether one state is well formed. These
//! rules say whether the step between two well-formed states lost something:
//! a pane shown twice, a child parted from its parent, a locked tab emptied.
//!
//! The server's model includes this file too
//! (`phux-server/src/runtime/organization/tests/model.rs`), so both sides
//! are held to one statement of the rules.

use phux_core::{
    ArrangementOwner, EntryRef, EntryTarget, ExecState, ExitPolicy, Group, InverseEdit, Op,
    OperationId, Org, Resource, ResourceKey, ResourceKind, Session, SessionKey, SessionLifetime,
};

/// A rule a committed step broke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Fault {
    /// A parent changed session and a bound child stayed.
    ChildLeftBehind,
    /// A bound child changed session and its parent stayed.
    ChildMovedAlone,
    /// One pane now has two places in a layout.
    PlacedTwice,
    /// A move took the last pane that kept a locked tab open.
    LockedTabMovedAway,
    /// A close, removal or replace took the last pane that kept a locked tab
    /// open.
    LockedTabClosed,
    /// A session ended while one of its tabs still showed a pane on another
    /// host.
    RemotePaneEndedWithSession,
    /// A persistent session went though nothing asked for the session to end.
    PersistentSessionEnded,
    /// A tab the command did not name was renamed, reordered, or lost a pane
    /// that is still in the session.
    UnnamedTabChanged,
}

/// What a command asks for, as far as the rules care.
#[derive(Debug, Clone, Default)]
pub(crate) struct Intent {
    /// Sessions it names to end, or to end once empty.
    pub ends: Vec<SessionKey>,
    /// Panes it takes out of their tab and keeps running.
    pub hides: Vec<ResourceKey>,
    /// It moves panes between sessions.
    pub moves: bool,
    /// It unlocks a tab, or reports what a process did by itself: either may
    /// empty a locked tab.
    pub empties_locks: bool,
    /// It rewrites a whole layout.
    pub rewrites: bool,
}

impl From<&Op> for Intent {
    fn from(op: &Op) -> Self {
        Self {
            ends: match op {
                Op::SessionKill { session }
                | Op::SessionDelete { session }
                | Op::SessionSetLifetime { session, .. } => vec![*session],
                _ => Vec::new(),
            },
            hides: Vec::new(),
            moves: matches!(
                op,
                Op::ResourceMove { .. } | Op::ResourceMoveMany { .. } | Op::OrganizationUndo { .. }
            ),
            empties_locks: op.is_report()
                || matches!(op, Op::ArrangementLock { locked: false, .. }),
            rewrites: matches!(
                op,
                Op::ArrangementReplace { .. } | Op::OrganizationUndo { .. }
            ),
        }
    }
}

/// Every rule the step from `before` to `after` broke.
pub(crate) fn faults(before: &Org, after: &Org, intent: &Intent) -> Vec<Fault> {
    let mut faults = Vec::new();
    children(before, after, &mut faults);
    for old in before.sessions() {
        let new = after.session(&old.key);
        let (was, now) = (groups(before, Some(old)), groups(after, new));
        if repeats(now) > repeats(was) {
            faults.push(Fault::PlacedTwice);
        }
        let asked = intent.ends.contains(&old.key);
        if new.is_none() && !asked {
            if was.iter().any(shows_remote) {
                faults.push(Fault::RemotePaneEndedWithSession);
            }
            if old.lifetime == SessionLifetime::Persistent {
                faults.push(Fault::PersistentSessionEnded);
            }
        }
        if !asked && !intent.empties_locks && !keeps_locked_tabs((before, was), (after, now)) {
            faults.push(if intent.moves {
                Fault::LockedTabMovedAway
            } else {
                Fault::LockedTabClosed
            });
        }
        if new.is_some() && !intent.rewrites && !untouched(after, old.key, was, now, &intent.hides)
        {
            faults.push(Fault::UnnamedTabChanged);
        }
    }
    faults
}

/// The faults that undoing `original` brings back because they were there
/// before it: a child apart from its parent, a pane placed twice.
pub(crate) fn undo_brings_back(org: &Org, original: &OperationId) -> Vec<Fault> {
    let undo = org.receipt(original).and_then(|r| r.undo.as_ref());
    let inverse = undo.map_or(&[][..], |undo| &undo.inverse);
    let home = |key: &ResourceKey| {
        let back = inverse.iter().find_map(|edit| match edit {
            InverseEdit::Membership { resource, to } if resource == key => Some(*to),
            _ => None,
        });
        back.or_else(|| org.resource(key).map(|r| r.session))
    };
    let parts = org.resources().any(|child| {
        let parent = terminal_of(org, child).map(|parent| parent.key);
        parent.is_some_and(|parent| home(&parent) != home(&child.key))
    });
    let doubled = inverse
        .iter()
        .any(|edit| matches!(edit, InverseEdit::Arrangement { groups, .. } if repeats(groups) > 0));
    let mut faults = Vec::new();
    if parts {
        faults.extend([Fault::ChildMovedAlone, Fault::ChildLeftBehind]);
    }
    if doubled {
        faults.push(Fault::PlacedTwice);
    }
    faults
}

fn children(before: &Org, after: &Org, faults: &mut Vec<Fault>) {
    for child in before.resources() {
        let Some(parent) = terminal_of(before, child) else {
            continue;
        };
        let (Some(child_now), Some(parent_now)) =
            (after.resource(&child.key), after.resource(&parent.key))
        else {
            continue;
        };
        if parent.session == child.session && parent_now.session != child_now.session {
            faults.push(if parent_now.session == parent.session {
                Fault::ChildMovedAlone
            } else {
                Fault::ChildLeftBehind
            });
        }
    }
}

/// Every locked tab something kept open is still there, locked and kept open.
/// A tab only a remote pane kept, in a session that is gone, is
/// [`Fault::RemotePaneEndedWithSession`] instead.
fn keeps_locked_tabs((before, was): (&Org, &[Group]), (after, now): (&Org, &[Group])) -> bool {
    let ended = now.is_empty();
    was.iter()
        .filter(|g| g.locked && held_open(before, g))
        .filter(|g| !ended || !shows_remote(g))
        .all(|g| {
            now.iter()
                .any(|n| n.id == g.id && n.locked && held_open(after, n))
        })
}

/// Tabs in both layouts keep their name and order, and lose only panes that
/// left the session or that the command `hides`.
fn untouched(
    after: &Org,
    session: SessionKey,
    was: &[Group],
    now: &[Group],
    hides: &[ResourceKey],
) -> bool {
    let common: Vec<_> = was
        .iter()
        .filter(|g| now.iter().any(|n| n.id == g.id))
        .collect();
    let mut kept = now.iter().filter(|n| was.iter().any(|g| g.id == n.id));
    let same_tabs = common.iter().all(|g| {
        kept.next()
            .is_some_and(|n| n.id == g.id && n.name == g.name)
    });
    let shown: Vec<_> = now.iter().flat_map(entries).collect();
    let same_panes = was.iter().flat_map(entries).all(|entry| {
        shown.iter().any(|e| e.target == entry.target)
            || entry.resource().is_some_and(|r| {
                hides.contains(&r) || after.resource(&r).is_none_or(|r| r.session != session)
            })
    });
    same_tabs && same_panes
}

/// Whether anything keeps `group` open: a pane on another host, or a member
/// that is not already on its way out.
fn held_open(org: &Org, group: &Group) -> bool {
    entries(group).any(|entry| match entry.target {
        EntryTarget::Satellite { .. } => true,
        EntryTarget::Member(key) => !leaving(org, key),
    })
}

/// Whether `key` closes once what is already stopping has stopped. A child
/// goes with its parent, whatever becomes of the parent's record.
fn leaving(org: &Org, key: ResourceKey) -> bool {
    let stopping = |key: &ResourceKey| {
        org.resource(key)
            .and_then(|r| r.activation.as_ref())
            .is_some_and(|a| a.state == ExecState::Stopping)
    };
    let Some(record) = org.resource(&key) else {
        return false;
    };
    (stopping(&key) && record.on_exit == ExitPolicy::Remove)
        || terminal_of(org, record).is_some_and(|parent| stopping(&parent.key))
}

/// The terminal a child goes with. A terminal goes with none, though its
/// record may say where it was opened from; a job never has one.
pub(crate) fn terminal_of<'a>(org: &'a Org, child: &Resource) -> Option<&'a Resource> {
    let alone = [ResourceKind::Terminal, ResourceKind::Process];
    let named = child.provenance.parent?;
    let parent = org.resource(&named)?;
    (!alone.contains(&child.kind) && parent.kind == ResourceKind::Terminal).then_some(parent)
}

pub(crate) fn groups<'a>(org: &'a Org, session: Option<&Session>) -> &'a [Group] {
    session
        .and_then(|s| s.arrangement)
        .and_then(|key| org.arrangement(&key))
        .map_or(&[], |a| {
            debug_assert!(matches!(a.owner, ArrangementOwner::Session(_)));
            &a.groups
        })
}

/// Every entry of `group`, the ones behind others in a slot included.
pub(crate) fn entries(group: &Group) -> impl Iterator<Item = &EntryRef> {
    group
        .tree
        .leaves()
        .into_iter()
        .flat_map(EntryRef::slot_entries)
}

fn shows_remote(group: &Group) -> bool {
    entries(group).any(|entry| entry.resource().is_none())
}

/// How many entries show a member some earlier entry already shows.
fn repeats(groups: &[Group]) -> usize {
    let mut members: Vec<_> = groups
        .iter()
        .flat_map(entries)
        .filter_map(EntryRef::resource)
        .collect();
    let all = members.len();
    members.sort();
    members.dedup();
    all - members.len()
}
