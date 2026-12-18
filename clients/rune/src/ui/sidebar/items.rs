//! What a session's rows are: its tabs, then the resources no tab holds.

use phux_protocol::ids::{ResourceId, SessionKey};
use std::collections::HashMap;

use super::super::item::Item;
use crate::addressable::Addressable;
use crate::desk::{Desk, Tab};

/// A session's rows: its tabs, in their order, each holding the listed
/// resources it places; then each listed resource no tab holds, as the
/// server lists them. Without an arrangement, every resource is a row.
pub(super) fn items<'a>(tabs: &'a [Tab], rows: &[&'a Addressable]) -> Vec<Item<'a>> {
    let mut placed = std::collections::HashSet::new();
    let mut out: Vec<Item<'_>> = tabs
        .iter()
        .filter_map(|tab| {
            let members: Vec<&Addressable> = (tab.resources.iter())
                .filter_map(|id| rows.iter().find(|r| r.id == *id).copied())
                .filter(|r| placed.insert(r.id.clone()))
                .collect();
            Item::tab(tab, members)
        })
        .collect();
    out.extend(
        (rows.iter())
            .filter(|r| !placed.contains(&r.id))
            .map(|r| Item::alone(r)),
    );
    pair_views(&mut out, rows, &placed);
    out
}

/// Pair only unambiguous, visible siblings. Explicit placement wins.
fn pair_views<'a>(
    items: &mut Vec<Item<'a>>,
    rows: &[&'a Addressable],
    placed: &std::collections::HashSet<ResourceId>,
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
    let mut paired = std::collections::HashSet::new();
    for item in items.iter_mut() {
        let [terminal] = item.members() else { continue };
        let Some(&Some(child)) = choices.get(&terminal.id) else {
            continue;
        };
        if terminal.kind.is_terminal()
            && terminal.id.host().is_none()
            && child.id.host().is_none()
            && child.session_id == terminal.session_id
            && !placed.contains(&child.id)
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
