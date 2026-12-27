//! What became of the slot tabs when a client wrote a layout without them.

use std::collections::HashSet;

use phux_core::{EntryRef, EntryTarget, Group};

/// `groups`, from a replacement that doesn't carry slot tabs, with each
/// slot's tabs as they stand in `current`.
///
/// A slot is found by its leaf's entry id, else by its default's target
/// (the legacy layout adapter mints fresh ids). A tab the replacement
/// places elsewhere stays there, and a slot the replacement removed loses
/// its tabs, which stay members.
#[must_use]
pub(super) fn carry_tabs(current: &[Group], groups: &[Group]) -> Vec<Group> {
    let slots: Vec<&EntryRef> = current
        .iter()
        .flat_map(|g| g.tree.leaves())
        .filter(|leaf| !leaf.tabs.is_empty())
        .collect();
    if slots.is_empty() {
        return groups.to_vec();
    }
    let placed: HashSet<&EntryTarget> = groups
        .iter()
        .flat_map(|g| g.tree.leaves())
        .flat_map(EntryRef::slot_entries)
        .map(|entry| &entry.target)
        .collect();
    groups
        .iter()
        .map(|g| Group {
            tree: g.tree.map(&mut |leaf: &EntryRef| {
                let old = slots
                    .iter()
                    .find(|s| s.entry == leaf.entry)
                    .or_else(|| slots.iter().find(|s| s.target == leaf.target));
                match old {
                    Some(old) if leaf.tabs.is_empty() => carried_onto(old, leaf, &placed),
                    _ => leaf.clone(),
                }
            }),
            ..g.clone()
        })
        .collect()
}

/// `leaf` (a replacement's default) with this slot's other tabs around
/// it, less any the replacement placed itself.
fn carried_onto(slot: &EntryRef, leaf: &EntryRef, placed: &HashSet<&EntryTarget>) -> EntryRef {
    let (strip, shown) = slot.strip();
    let mut at = shown;
    let mut kept = Vec::with_capacity(strip.len());
    for (index, entry) in strip.into_iter().enumerate() {
        if index == shown {
            at = kept.len();
            kept.push(leaf.alone());
        } else if !placed.contains(&entry.target) {
            kept.push(entry);
        }
    }
    EntryRef::from_strip(kept, at).unwrap_or_else(|| leaf.clone())
}
