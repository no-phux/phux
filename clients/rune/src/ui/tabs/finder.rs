//! Crowded strips offer one searchable row per tab, not one per split.

use super::{Desk, El, FIT, Tokens, icons, navigation_label, navigation_label_by};
use crate::addressable::Addressable;
use crate::desk::Tab;
use crate::palette::{self, Hit, Item, Target};
use phux_protocol::ids::ResourceId;

pub(super) fn button(desk: &Desk, t: &Tokens, room: f32, count: usize) -> Option<El> {
    // Measure before reserving the button so the threshold is stable. Never
    // squeeze the current tab's label or its close target to make it fit.
    if count < 2
        || room < FIT.active_least + FIT.after * 2.0
        || FIT.share(room, count) >= FIT.roomy
        || desk.displayed_session().is_none()
    {
        return None;
    }
    let button =
        crate::ui::controls::icon_press(&icons::CHEVRON, "Find tab", "tab-find", t, Desk::find_tab);
    Some(button.help("Find tab by name or number"))
}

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
    use crate::keys::plain;
    use crate::test_support::{app, drive::run_frames, tab, terminal::Replica};
    use rune::{Key, Runtime};

    fn crowded() -> Runtime<Desk> {
        let replica = Replica::new(80, 24, 12);
        let mut desk = replica.window();
        replica.show(&mut desk);
        // No Desk::poll here: the installed receiver blocks plugin scans across searches.
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        drop(crate::test_support::ui_cycle::hold_plugin_catalog(
            &mut desk,
        ));
        desk.set_sidebar_open(false);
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

    fn search(rt: &mut Runtime<Desk>, words: &str) {
        let (x, y) = rt.find("tab-find").expect("Find tab");
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        run_frames(rt, 5);
        assert_eq!(rt.state.palette_hits().len(), 12);
        rt.key(plain(Key::Text(words.into())));
        run_frames(rt, 4);
    }

    #[test]
    fn find_an_offscreen_tab_by_name_or_number_without_creating_anything() {
        let mut rt = crowded();
        search(&mut rt, "no such tab");
        assert!(rt.state.palette_hits().is_empty());
        rt.key(plain(Key::Escape));
        run_frames(&mut rt, 20);
        assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(1)));
        search(&mut rt, "12");
        assert_eq!(rt.state.palette_hits()[0].item.title, "Deploy preview");
        rt.key(plain(Key::Escape));
        run_frames(&mut rt, 20);
        search(&mut rt, "deploy");
        rt.key(plain(Key::Enter));
        run_frames(&mut rt, 4);
        assert!(!rt.state.palette_open);
        assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(12)));
        crate::test_support::no_terminal_input(&rt.state);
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

    #[test]
    fn a_folded_session_menu_leaves_the_finder_for_compact_tabs() {
        let replica = Replica::new(80, 24, 1);
        let mut desk = replica.window();
        replica.show(&mut desk);
        desk.set_sidebar_open(false);
        desk.connection.tabs.list = vec![tab(0, true)];
        let mut rt = app(desk, (1100.0, 720.0), 1.0);
        let gap = crate::ui::tokens_for(true, None).space.s1;
        let (count, menu) = (760_u16..=1300)
            .step_by(20)
            .find_map(|width| {
                rt.set_viewport((f32::from(width), 720.0), 1.0);
                run_frames(&mut rt, 4);
                let room = rt.state.connection.tabs.room;
                let menu = rt.presented(super::super::session_menu::BUTTON)?.0[2];
                let budget = room - menu - gap;
                let count = (2..=20_u8).find(|&count| {
                    let count = usize::from(count);
                    FIT.share(room, count) >= FIT.roomy
                        && FIT.share(budget, count) < FIT.roomy
                        && budget >= FIT.active_least + FIT.after * 2.0
                })?;
                Some((count, menu))
            })
            .expect("a width where the menu makes tabs compact");
        rt.update(move |d, _| {
            d.connection.tabs.list = (0..count).map(|i| tab(i, i == 0)).collect();
        });
        run_frames(&mut rt, 5);
        assert!(
            rt.presented("tab-find").is_some(),
            "{count} compact tabs beside a {menu}pt session menu still offer Find tab"
        );
    }

    #[test]
    fn up_from_the_first_row_reaches_the_last_tab_beyond_the_general_cap() {
        let mut rt = crowded();
        rt.update(|d, _| {
            for n in 13..=73_u8 {
                let mut item = tab(n, false);
                item.resources.push(ResourceId::local(u32::from(n)));
                d.connection.tabs.list.push(item);
            }
            d.find_tab();
        });
        run_frames(&mut rt, 5);
        rt.key(plain(Key::Up));
        run_frames(&mut rt, 5);
        assert_eq!(rt.state.palette_pick(73), Some(72));
        assert!(rt.presented("palette-row-72").is_some());
    }

    #[test]
    fn a_disappearing_search_result_cannot_activate_its_replacement() {
        let mut rt = crowded();
        search(&mut rt, "deploy");
        let target = rt.state.palette_hits()[0].item.target.clone();
        rt.update(|d, tx| {
            // A new tab took over the old tab's terminal and name.
            d.connection.tabs.list.last_mut().unwrap().id = [99; 16];
            d.palette_run_target(target, tx);
        });
        assert!(rt.state.palette_open);
        assert_eq!(rt.state.shown_resource(), Some(&ResourceId::local(1)));
    }
}
