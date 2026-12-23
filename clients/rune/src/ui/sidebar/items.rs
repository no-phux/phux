//! What a session's rows are: its tabs, then the resources no tab holds.

use phux_protocol::ids::{ResourceId, SessionKey};
use std::collections::{HashMap, HashSet};

use super::super::item::Item;
use crate::addressable::Addressable;
use crate::desk::{Desk, Tab};

/// Rows still waiting for a tab are `Some`; a tab has taken the rest.
type Placement<'a> = HashMap<&'a ResourceId, Option<&'a Addressable>>;

/// A session's rows: its tabs, in their order, each holding the listed
/// resources it places; then each listed resource no tab holds, as the
/// server lists them. Without an arrangement, every resource is a row.
pub(super) fn items<'a>(tabs: &'a [Tab], rows: &[&'a Addressable]) -> Vec<Item<'a>> {
    // At most one item per row: each tab item holds at least one row and a
    // row is placed at most once.
    let mut out: Vec<Item<'a>> = Vec::with_capacity(rows.len());
    let placement = place_tabs(tabs, rows, &mut out);
    for &row in rows {
        if unplaced(row, placement.as_ref()) {
            out.push(Item::alone(row));
        }
    }
    pair_views(&mut out, rows, placement.as_ref());
    out
}

fn place_tabs<'a>(
    tabs: &'a [Tab],
    rows: &[&'a Addressable],
    out: &mut Vec<Item<'a>>,
) -> Option<Placement<'a>> {
    if tabs.iter().all(|tab| tab.resources.is_empty()) {
        return None;
    }
    let mut by_id: Placement<'a> = HashMap::with_capacity(rows.len());
    for &row in rows {
        by_id.entry(&row.id).or_insert(Some(row));
    }
    for tab in tabs {
        let mut members = Vec::with_capacity(tab.members().count().min(rows.len()));
        for id in tab.members() {
            if let Some(row) = by_id.get_mut(id).and_then(Option::take) {
                members.push(row);
            }
        }
        if let Some(item) = Item::tab(tab, members) {
            out.push(item);
        }
    }
    Some(by_id)
}

fn unplaced(row: &Addressable, placement: Option<&Placement<'_>>) -> bool {
    placement.is_none_or(|by_id| by_id.get(&row.id).is_none_or(Option::is_some))
}

/// Pair only unambiguous, visible siblings. Explicit placement wins.
fn pair_views<'a>(
    items: &mut Vec<Item<'a>>,
    rows: &[&'a Addressable],
    placement: Option<&Placement<'a>>,
) {
    let mut choices = HashMap::new();
    for child in rows {
        let Some(parent) = child.agent.as_ref().and_then(|a| a.guardian.as_ref()) else {
            continue;
        };
        choices
            .entry(parent)
            .and_modify(|v| *v = None)
            .or_insert(Some(*child));
    }
    if choices.is_empty() {
        return;
    }
    let mut paired = HashSet::new();
    for item in items.iter_mut() {
        let [terminal] = item.members() else { continue };
        let Some(&Some(child)) = choices.get(&terminal.id) else {
            continue;
        };
        if terminal.kind.is_terminal()
            && terminal.id.host().is_none()
            && child.id.host().is_none()
            && child.session_id == terminal.session_id
            && unplaced(child, placement)
        {
            item.companion = Some(child);
            paired.insert(&child.id);
        }
    }
    items.retain(|item| !matches!(item.members(), [r] if paired.contains(&r.id)));
}

/// The row actually drawn for a resource, and its owning local session.
/// A row's lead is its identity, not the pane its press would activate.
pub(crate) fn focus_target(
    desk: &Desk,
    resource: &ResourceId,
) -> Option<(ResourceId, Option<SessionKey>)> {
    // Federated sessions still draw one row per resource, without local folding.
    if resource.host().is_some() {
        return Some((resource.clone(), None));
    }
    let all = desk.addressable();
    let shown = all.iter().find(|r| &r.id == resource)?;
    let session = desk
        .connection
        .topology
        .as_ref()?
        .sessions
        .iter()
        .find(|s| s.id == shown.session_id)?;
    let rows: Vec<_> = all.iter().filter(|r| r.session_id == session.id).collect();
    let tabs = desk.connection.tabs.by_session.get(&session.id);
    let item = items(tabs.map_or(&[][..], Vec::as_slice), &rows)
        .into_iter()
        .find(|item| item.holds(resource))?;
    let lead = item.lead(&desk.activities);
    Some((lead.id.clone(), session.key))
}
