//! Crowded strips offer one searchable row per tab, not one per split.

use super::{Desk, navigation_label, navigation_label_by};
use crate::addressable::Addressable;
use crate::desk::Tab;
use crate::palette::{self, Hit, Item, Target};
use phux_protocol::ids::ResourceId;

/// The exact tab number a query names: digits alone, or `tab N`.
fn tab_number(query: &str) -> Option<usize> {
    let query = query.trim();
    let (head, rest) = query.split_once(char::is_whitespace).unwrap_or((query, ""));
    let digits = if head.eq_ignore_ascii_case("tab") && !rest.is_empty() {
        rest.trim()
    } else {
        query
    };
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn hit(index: usize, tab: &Tab, id: ResourceId, title: String) -> Item {
    Item {
        title,
        detail: format!("Tab {}", index + 1),
        kind: "terminal",
        target: Target::Tab { tab: tab.id, id },
    }
}

/// The one row a tab number names, without indexing the whole workspace
/// for a query that can only pick one tab.
fn numbered_tab(desk: &Desk, resources: &[Addressable], number: usize) -> Option<Item> {
    let index = number.checked_sub(1)?;
    let tab = desk.connection.tabs.list.get(index)?;
    let id = desk.tab_destination(tab)?;
    let title = navigation_label_by(desk, tab, |wanted| {
        resources.iter().find(|r| &r.id == wanted)
    });
    Some(hit(index, tab, id, title))
}

pub(crate) fn tab_hits(desk: &Desk, query: &str) -> Vec<Hit> {
    let number = tab_number(query);
    let resources = desk.addressable();
    if let Some(number) = number {
        let items = numbered_tab(desk, &resources, number).into_iter().collect();
        return palette::rank(items, "");
    }
    let items = {
        let all = resources.iter().map(|r| (&r.id, r)).collect();
        desk.connection
            .tabs
            .list
            .iter()
            .enumerate()
            .filter_map(|(index, tab)| {
                let id = desk.tab_destination(tab)?;
                Some(hit(index, tab, id, navigation_label(desk, tab, &all)))
            })
            .collect()
    };
    palette::rank(items, query)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::{app, drive::run_frames, tab, terminal::Replica};
    use rune::Runtime;

    fn crowded() -> Runtime<Desk> {
        let replica = Replica::new(80, 24, 12);
        let mut desk = replica.window();
        replica.show(&mut desk);
        for n in 1..=12_u8 {
            let mut item = tab(n, n == 1);
            item.resources.push(ResourceId::local(u32::from(n)));
            item.name = if n == 12 { "Deploy preview" } else { "Shell" }.into();
            desk.connection.tabs.list.push(item);
        }
        let mut rt = app(desk, (760.0, 500.0), 1.0);
        rt.on_key = Some(Desk::key);
        run_frames(&mut rt, 5);
        rt
    }

    #[test]
    fn numbers_are_exact_and_shared_labels_are_not_search_terms() {
        let rt = crowded();
        assert_eq!(tab_hits(&rt.state, "1").len(), 1);
        for query in ["12", "tab 12", "Tab 12"] {
            assert_eq!(tab_hits(&rt.state, query)[0].item.title, "Deploy preview");
        }
        for query in ["0", "13", "ab", "terminal", "tab 13", "tab"] {
            assert!(tab_hits(&rt.state, query).is_empty(), "{query}");
        }
    }
}
