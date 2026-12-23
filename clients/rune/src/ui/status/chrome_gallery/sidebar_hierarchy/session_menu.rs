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

/// Right-click a sidebar row: its tab's menu when the tab is the shown
/// session's, else its session's menu; it never selects the row.
#[test]
fn a_sidebar_row_right_click_opens_its_tab_or_session_menu() -> Result<(), String> {
    let mut rt = window((1100, 720), true, "normal");
    let key = (rt.state.ordered_sessions().iter())
        .find(|s| s.id == 1)
        .and_then(|s| s.key)
        .ok_or("session 1 has a key")?;
    let row = crate::ui::element_keys::sidebar_row(&ResourceId::local(1));
    let click = |rt: &mut Runtime<Desk>| -> Result<(), String> {
        rt.update(|d, _| d.pointer.menu = None);
        crate::test_support::drive::settle(rt);
        let (x, y) = rt.find(&row).ok_or("a sidebar row")?;
        rt.secondary_down(x, y);
        rt.secondary_up(x, y);
        crate::test_support::drive::settle(rt);
        Ok(())
    };
    let selected = rt.state.selected_session_name();
    click(&mut rt)?;
    if rt.state.pointer.menu.is_none() || rt.state.pointer.menu_for != MenuFor::Session(key) {
        return Err(format!("no session menu: {:?}", rt.state.pointer.menu_for));
    }
    if rt.state.selected_session_name() != selected {
        return Err("the right-click selected the row".to_owned());
    }
    let tab = crate::desk::Tab {
        id: [9; 16],
        name: "1".into(),
        resources: vec![ResourceId::local(1)],
        active: true,
        stacked: Vec::new(),
        locked: false,
    };
    rt.update(|d, _| {
        d.connection.tabs.by_session.insert(1, vec![tab.clone()]);
        d.connection.tabs.list = vec![tab.clone()];
    });
    click(&mut rt)?;
    if rt.state.pointer.menu_for != MenuFor::Tab([9; 16]) {
        return Err(format!("no tab menu: {:?}", rt.state.pointer.menu_for));
    }
    Ok(())
}
