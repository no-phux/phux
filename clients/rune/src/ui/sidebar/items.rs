//! What a session's rows are: its tabs, then the resources no tab holds.

use phux_protocol::ids::ResourceId;
use std::collections::{HashMap, HashSet};

use super::super::item::Item;
use crate::addressable::Addressable;
use crate::desk::Tab;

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

#[cfg(test)]
mod tests {
    use phux_protocol::ids::ResourceId;

    use super::*;

    #[test]
    fn ancestry_and_cycles_never_invent_tab_membership() {
        let pane = |id: u32, parent: Option<u32>| crate::addressable::Addressable {
            id: ResourceId::local(id),
            label: String::new(),
            session_id: 1,
            session: "work".to_owned(),
            kind: phux_protocol::ids::ResourceKind::Terminal,
            mirror: "",
            parent: parent.map(ResourceId::local),
            program: None,
            agent: None,
        };
        // 3 is 2's child, so it sits with 2 under 1; 4's parent closed; 5 and
        // 6 name each other.
        let panes = [
            pane(1, None),
            pane(2, Some(1)),
            pane(3, Some(2)),
            pane(4, Some(9)),
            pane(5, Some(6)),
            pane(6, Some(5)),
        ];
        let rows: Vec<_> = panes.iter().collect();
        let items = items(&[], &rows);
        assert_eq!(items.len(), 6);
        assert!(items.iter().all(|item| item.members().len() == 1));
    }
}
