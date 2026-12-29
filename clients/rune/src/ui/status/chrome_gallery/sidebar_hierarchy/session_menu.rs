//! A sidebar session's right-click menu: New Tab, Rename, Move Up and
//! Down, and Close, as the phone's held menu offers them.

use super::*;
use crate::desk::{MenuEntry, MenuFor, Pending};
use phux_protocol::ids::SessionKey;

fn open_menu(rt: &mut Runtime<Desk>, session: u32) {
    let header = crate::ui::element_keys::session_header(session);
    rt.update(|_, tx| tx.scroll_into_view(&header));
    crate::test_support::drive::settle(rt);
    let (x, y) = rt.find(&header).expect("a session header");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    crate::test_support::drive::settle(rt);
}

fn pick(rt: &mut Runtime<Desk>, title: &str) {
    let row = (rt.elements().into_iter())
        .find(|e| e.role == "menuitem" && e.label.as_deref() == Some(title))
        .and_then(|e| e.key)
        .unwrap_or_else(|| panic!("a {title} row"));
    let (x, y) = rt.find(&row).expect("drawn");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    crate::test_support::drive::settle(rt);
}

fn ordered(rt: &Runtime<Desk>) -> Vec<SessionKey> {
    (rt.state.ordered_sessions().iter())
        .filter_map(|s| s.key)
        .collect()
}

#[test]
fn a_session_row_right_click_offers_rename_new_tab_move_and_close() {
    let mut rt = window((1100, 720), true, "normal");
    let selected = rt.state.selected_session_name();
    let before = ordered(&rt);
    let first = before[0];
    let id = (rt.state.ordered_sessions().iter())
        .find(|s| s.key == Some(first))
        .map(|s| s.id)
        .unwrap();
    open_menu(&mut rt, id);
    assert_eq!(rt.state.pointer.menu_for, MenuFor::Session(first));
    assert_eq!(rt.state.selected_session_name(), selected, "never selects");
    let titles: Vec<_> = (rt.state.context_entries().into_iter())
        .map(|entry| match entry {
            MenuEntry::Row(row) => {
                format!("{}{}", row.title, if row.disabled { " (off)" } else { "" })
            }
            _ => "-".to_owned(),
        })
        .collect();
    assert_eq!(
        titles,
        [
            "New Tab in Session",
            "Rename Session…",
            "-",
            "Move Up (off)",
            "Move Down",
            "-",
            "Close Session"
        ]
    );

    pick(&mut rt, "Move Down");
    let mut moved = before;
    moved.swap(0, 1);
    assert_eq!(rt.state.connection.reorder.order(), moved.as_slice());
    assert_eq!(ordered(&rt), moved, "the sidebar takes it at once");

    open_menu(&mut rt, id);
    pick(&mut rt, "Close Session");
    let name = (rt.state.ordered_sessions().iter())
        .find(|s| s.key == Some(first))
        .map(|s| s.name.clone())
        .unwrap();
    assert_eq!(rt.state.pending, Some(Pending::CloseSession(first, name)));
    assert!(rt.state.pointer.menu.is_none());
}

#[test]
fn a_session_menu_renames_without_selecting() {
    let mut rt = window((1100, 720), true, "normal");
    let second = ordered(&rt)[1];
    let (id, name) = (rt.state.ordered_sessions().iter())
        .find(|s| s.key == Some(second))
        .map(|s| (s.id, s.name.clone()))
        .unwrap();
    let selected = rt.state.selected_session_name();
    open_menu(&mut rt, id);
    pick(&mut rt, "Rename Session…");
    assert_eq!(
        rt.state.connection.tabs.renaming,
        Some(crate::desk::Renaming::Session(second))
    );
    assert_eq!(rt.state.connection.tabs.rename_field.text, name);
    assert_eq!(rt.state.selected_session_name(), selected);
}

/// The three right-click menus as drawn: a sidebar session's, a tab's
/// (with Move to Session) and a pane's, light and dark.
#[test]
fn context_menu_visual_review_frames() {
    let gpu = crate::test_support::gpu();
    let size = (1100, 720);
    for (dark, theme) in [(true, "dark"), (false, "light")] {
        for scene in ["sidebar-session-menu", "tab-menu", "pane-menu", "which-key"] {
            let mut rt = window(size, dark, "normal");
            match scene {
                "sidebar-session-menu" => open_menu(&mut rt, 1),
                "tab-menu" => rt.update(|d, _| {
                    d.connection.tabs.list = vec![crate::desk::Tab {
                        id: [7; 16],
                        name: "1".into(),
                        resources: Vec::new(),
                        active: true,
                        stacked: Vec::new(),
                        locked: false,
                    }];
                    d.pointer.menu_for = MenuFor::Tab([7; 16]);
                    d.pointer.submenu = true;
                    d.pointer.menu = Some(rune::PointerPress { x: 420.0, y: 60.0 });
                }),
                "which-key" => which_key(&mut rt),
                _ => rt.update(|d, _| {
                    d.pointer.menu = Some(rune::PointerPress { x: 520.0, y: 200.0 });
                }),
            }
            let format = rune::render::OFFSCREEN_FORMAT.remove_srgb_suffix();
            let mut renderer = rune::render::Renderer::new(&gpu.device, format);
            renderer.set_srgb_blend(true);
            let name = format!("{scene}-{theme}-{}x{}-2x", size.0, size.1);
            super::super::sidebar_focus::capture(gpu, &mut renderer, &mut rt, size, &name);
        }
    }
}

/// Control-B pressed and left: the which-key panel lists what can follow.
fn which_key(rt: &mut Runtime<Desk>) {
    let mut file = phux_config_core::RuneCfg::default();
    for (key, name) in [
        ("ctrl+b>v", "split-right"),
        ("ctrl+b>%", "split-down"),
        ("ctrl+b>z", "zoom-pane"),
        ("ctrl+b>x", "close-terminal"),
        ("ctrl+b>w>n", "next-tab"),
    ] {
        file.keys.chords.insert(key.to_owned(), name.to_owned());
    }
    rt.update(|d, tx| {
        d.features.keys = crate::keys::Keymap::from_file(&file);
        let mods = rune::Mods {
            ctrl: true,
            ..rune::Mods::default()
        };
        let key = rune::Key::Text("b".into());
        d.key(&rune::KeyEvent { key, mods }, tx);
        d.which_key_due(f64::MAX);
    });
    assert!(rt.state.features.typing.shown);
}

fn right_click(rt: &mut Runtime<Desk>, resource: u32) {
    let row = crate::ui::element_keys::sidebar_row(&ResourceId::local(resource));
    rt.update(|d, _| d.close_menu());
    crate::test_support::drive::settle(rt);
    let (x, y) = rt.find(&row).expect("a sidebar row");
    rt.secondary_down(x, y);
    rt.secondary_up(x, y);
    crate::test_support::drive::settle(rt);
}

fn tab(id: u8, resource: u32) -> crate::desk::Tab {
    crate::desk::Tab {
        id: [id; 16],
        name: "1".into(),
        resources: vec![ResourceId::local(resource)],
        active: false,
        stacked: Vec::new(),
        locked: false,
    }
}

fn titles(rt: &Runtime<Desk>) -> Vec<String> {
    (rt.state.context_entries().into_iter())
        .filter_map(|entry| match entry {
            MenuEntry::Row(row) if row.disabled => Some(format!("{} (off)", row.title)),
            MenuEntry::Row(row) => Some(row.title),
            _ => None,
        })
        .collect()
}

/// Right-click a sidebar row: the tab strip's menu when the tab is the
/// shown session's; it never selects the row.
#[test]
fn a_shown_session_s_row_opens_its_tab_menu() {
    let mut rt = window((1100, 720), true, "normal");
    let selected = rt.state.selected_session_name();
    rt.update(|d, _| {
        d.connection.tabs.by_session.insert(1, vec![tab(9, 1)]);
        d.connection.tabs.list = vec![tab(9, 1)];
    });
    right_click(&mut rt, 1);
    assert_eq!(rt.state.pointer.menu_for, MenuFor::Tab([9; 16]));
    assert_eq!(rt.state.selected_session_name(), selected, "never selects");
}

/// A row of a session that is not on screen closes its own tab, never the
/// session around it.
#[test]
fn a_background_row_closes_its_tab_not_its_session() {
    let mut rt = window((1100, 720), true, "normal");
    rt.update(|d, _| {
        let tabs = vec![tab(8, 1), tab(9, 2)];
        d.connection.tabs.by_session.insert(1, tabs);
        d.settings.confirm_close = true;
    });
    let shown = rt.state.shown_resource().cloned();
    right_click(&mut rt, 2);
    assert_eq!(
        titles(&rt),
        ["New Tab in Session", "Rename Session…", "Close Tab"]
    );
    pick(&mut rt, "Close Tab");
    assert_eq!(
        rt.state.pending,
        Some(Pending::CloseTab(vec![ResourceId::local(2)])),
        "the question is about that tab alone"
    );
    assert_eq!(rt.state.shown_resource().cloned(), shown, "never selects");

    rt.update(|d, _| {
        d.cancel_pending();
        d.connection.tabs.by_session.get_mut(&1).unwrap()[1].locked = true;
    });
    right_click(&mut rt, 2);
    assert_eq!(titles(&rt).last().unwrap(), "Close Tab (off)");
}

/// A pane no tab holds closes alone too.
#[test]
fn a_tabless_row_closes_its_pane_not_its_session() {
    let mut rt = window((1100, 720), true, "normal");
    rt.update(|d, _| d.settings.confirm_close = true);
    right_click(&mut rt, 2);
    assert_eq!(
        titles(&rt),
        ["New Tab in Session", "Rename Session…", "Close Pane"]
    );
    pick(&mut rt, "Close Pane");
    assert_eq!(rt.state.pending, Some(Pending::Close(ResourceId::local(2))));
}
