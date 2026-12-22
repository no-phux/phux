//! Tab locks: which locked tab a change would leave with nothing in it
//! (`docs/organization.md`).

use std::collections::HashSet;

use super::{EntryRef, EntryTarget, Group};
use crate::activation::{ExecState, ExitPolicy};
use crate::keys::{ResourceKey, SessionKey};
use crate::org::Org;

/// The locked tab that losing `closing` would empty, by its label.
///
/// Judged on the planned result: a pane that is already closing does not
/// keep a tab, and a pane on another host does. `None` when no locked tab
/// would go.
#[must_use]
pub fn locked_tab_closed_by(org: &Org, closing: &[ResourceKey]) -> Option<String> {
    let sessions: HashSet<SessionKey> = closing
        .iter()
        .filter_map(|key| org.resource(key).map(|r| r.session))
        .collect();
    sessions.into_iter().find_map(|session| {
        let key = org.session(&session)?.arrangement?;
        let groups = &org.arrangement(&key)?.groups;
        groups
            .iter()
            .enumerate()
            .find(|(_, group)| group.locked && empties(org, group, closing))
            .map(|(index, group)| tab_label(group, index))
    })
}

/// Whether `group` shows something in `closing` and nothing that would stay.
fn empties(org: &Org, group: &Group, closing: &[ResourceKey]) -> bool {
    members(group).any(|key| closing.contains(&key)) && !held_open(org, group, closing)
}

/// Whether anything keeps `group` once `closing` is gone.
pub(crate) fn held_open(org: &Org, group: &Group, closing: &[ResourceKey]) -> bool {
    entries(group).any(|entry| match entry.target {
        EntryTarget::Satellite { .. } => true,
        EntryTarget::Member(key) => !closing.contains(&key) && !leaving(org, key),
    })
}

fn entries(group: &Group) -> impl Iterator<Item = &EntryRef> {
    let leaves = group.tree.leaves().into_iter();
    leaves.flat_map(EntryRef::slot_entries)
}

fn members(group: &Group) -> impl Iterator<Item = ResourceKey> {
    entries(group).filter_map(EntryRef::resource)
}

/// Whether `key`'s record goes once what is already stopping has stopped.
/// What is bound to a stopping resource closes with it, even when the
/// resource itself is kept.
fn leaving(org: &Org, key: ResourceKey) -> bool {
    let Some(record) = org.resource(&key) else {
        return false;
    };
    (stopping(org, key) && record.on_exit == ExitPolicy::Remove)
        || record
            .provenance
            .parent
            .is_some_and(|parent| stopping(org, parent) || leaving(org, parent))
}

fn stopping(org: &Org, key: ResourceKey) -> bool {
    org.resource(&key)
        .and_then(|r| r.activation.as_ref())
        .is_some_and(|a| a.state == ExecState::Stopping)
}

/// How a refusal names a group: its name, else its place as `SESSION:N`
/// writes it.
#[must_use]
pub fn tab_label(group: &Group, index: usize) -> String {
    group
        .name
        .as_ref()
        .map_or_else(|| format!("tab :{index}"), |name| format!("tab {name:?}"))
}
