use std::collections::BTreeMap;

use super::*;

fn keymap(keys: &[(&str, &str)]) -> Keymap {
    let keys: BTreeMap<String, String> = keys
        .iter()
        .map(|(chord, action)| ((*chord).to_owned(), (*action).to_owned()))
        .collect();
    Keymap::new(&keys, true)
}

/// Every command item in the bar, submenus flattened, with where it goes.
fn flat(keys: &Keymap, state: MenuState) -> Vec<(Place, Entry)> {
    let mut out = Vec::new();
    for (place, entry) in spec(keys, state) {
        match entry {
            Entry::Submenu { items, .. } => out.extend(items.into_iter().map(|i| (place, i))),
            entry => out.push((place, entry)),
        }
    }
    out
}

fn find(keys: &Keymap, state: MenuState, wanted: Shortcut) -> (Place, Entry) {
    flat(keys, state)
        .into_iter()
        .find(|(_, e)| matches!(e, Entry::Item { action, .. } if *action == wanted))
        .unwrap_or_else(|| panic!("{wanted:?} is in the menu bar"))
}

fn chord_of(entry: &Entry) -> Option<rune::Shortcut> {
    match entry {
        Entry::Item { chord, .. } => chord.clone(),
        _ => None,
    }
}

fn shortcut(text: &str) -> rune::Shortcut {
    text.parse().expect("a chord")
}

#[test]
#[cfg(target_os = "macos")]
fn items_carry_the_default_chords() {
    let keys = Keymap::default();
    let state = MenuState::default();
    let (_, new) = find(&keys, state, Shortcut::NewTerminal);
    assert_eq!(chord_of(&new), Some(shortcut("cmd+t")));
    let (place, settings) = find(&keys, state, Shortcut::Settings);
    assert_eq!(chord_of(&settings), Some(shortcut("cmd+comma")));
    assert_eq!(place.menu, None, "Settings is in the app menu");
}

#[test]
fn menu_spec_shows_rebound_and_drops_unbound_chords() {
    let keys = keymap(&[("cmd+k", "close-tab"), ("cmd+w", "none")]);
    let state = MenuState::default();
    let (_, close) = find(&keys, state, Shortcut::CloseTab);
    assert_eq!(chord_of(&close), Some(shortcut("cmd+k")));
    let taken = shortcut("cmd+w");
    assert!(
        flat(&keys, state)
            .iter()
            .all(|(_, e)| chord_of(e).as_ref() != Some(&taken)),
        "a chord taken away is advertised nowhere"
    );
    // A command with no chord at all shows none.
    let keys = Keymap::new(&BTreeMap::new(), false);
    let (_, split) = find(&keys, state, Shortcut::SplitRight);
    assert_eq!(chord_of(&split), None);
}

#[test]
fn toggles_say_what_they_will_do() {
    let keys = Keymap::default();
    let title = |state: MenuState, action: Shortcut| match find(&keys, state, action).1 {
        Entry::Item { title, .. } => title,
        _ => unreachable!(),
    };
    let hidden = MenuState {
        sidebar: false,
        ..MenuState::default()
    };
    assert_eq!(title(hidden, Shortcut::ToggleSidebar), "Show Sidebar");
    assert_eq!(
        title(MenuState::default(), Shortcut::ToggleSidebar),
        "Hide Sidebar"
    );
    assert_eq!(
        title(hidden, Shortcut::ToggleFullScreen),
        "Enter Full Screen"
    );
    let full = MenuState {
        full_screen: true,
        ..MenuState::default()
    };
    assert_eq!(title(full, Shortcut::ToggleFullScreen), "Exit Full Screen");
}

#[test]
fn checks_and_greyed_items_follow_the_window() {
    let keys = Keymap::default();
    let flags = |state: MenuState, action: Shortcut| match find(&keys, state, action).1 {
        Entry::Item {
            enabled, checked, ..
        } => (enabled, checked),
        _ => unreachable!(),
    };
    let empty = MenuState::default();
    assert_eq!(flags(empty, Shortcut::CloseTerminal), (false, false));
    assert_eq!(flags(empty, Shortcut::CloseTab), (false, false));
    assert_eq!(flags(empty, Shortcut::CloseSession), (false, false));
    assert_eq!(flags(empty, Shortcut::NewSession), (true, false));
    let busy = MenuState {
        terminal: true,
        tab: true,
        session: true,
        zoomed: true,
        locked: true,
        ..empty
    };
    assert_eq!(flags(busy, Shortcut::CloseTerminal), (true, false));
    assert_eq!(flags(busy, Shortcut::ZoomPane), (true, true));
    assert_eq!(flags(busy, Shortcut::LockTab), (true, true));
}

#[test]
fn menus_are_grouped_and_each_command_is_filed_once() {
    let keys = Keymap::default();
    let entries = spec(&keys, MenuState::default());
    for menu in ["File", "Edit", "View", "Terminal", "Window", "Help"] {
        let lines = entries
            .iter()
            .filter(|(p, e)| p.menu == Some(menu) && *e == Entry::Line)
            .count();
        assert!(lines > 0, "{menu} has groups");
    }
    let developer = MenuState {
        developer: true,
        ..MenuState::default()
    };
    let mut seen = std::collections::BTreeSet::new();
    for (_, entry) in flat(&keys, developer) {
        if let Entry::Item { action, .. } = entry {
            assert!(keys::command(action).is_some(), "{action:?} is a command");
            assert!(
                seen.insert(format!("{action:?}")),
                "{action:?} is filed once"
            );
        }
    }
    // Every command the bar has offered stays reachable from it.
    for action in [
        Shortcut::RestoreSessions,
        Shortcut::ReviewRawRelaunch,
        Shortcut::KeyboardShortcuts,
        Shortcut::EssentialShortcuts,
        Shortcut::GetStarted,
        Shortcut::JumpToAttention,
        Shortcut::CheckForUpdates,
    ] {
        let _ = find(&keys, MenuState::default(), action);
    }
    // Developer commands wait for developer mode.
    for action in [Shortcut::CopyConfig, Shortcut::Galaxy] {
        let offered = |state| {
            flat(&keys, state)
                .into_iter()
                .any(|(_, e)| matches!(e, Entry::Item { action: a, .. } if a == action))
        };
        assert!(!offered(MenuState::default()), "{action:?} hidden");
        assert!(offered(developer), "{action:?} with developer mode");
    }
}

#[test]
fn find_lives_in_the_edit_menu_and_settings_out_of_view() {
    let keys = Keymap::default();
    let entries = spec(&keys, MenuState::default());
    let (place, _) = entries
        .iter()
        .find(|(_, e)| matches!(e, Entry::Submenu { title: "Find", .. }))
        .expect("a Find submenu");
    assert_eq!(place.menu, Some("Edit"));
    assert_eq!(place.after, Some("selectAll:"));
    let (place, _) = find(&keys, MenuState::default(), Shortcut::FindNext);
    assert_eq!(place.menu, Some("Edit"));
    let developer = MenuState {
        developer: true,
        ..MenuState::default()
    };
    let (place, _) = find(&keys, developer, Shortcut::CopyConfig);
    assert_ne!(place.menu, Some("View"));
    let (place, _) = find(&keys, MenuState::default(), Shortcut::NextTab);
    assert_eq!(
        (place.menu, place.after),
        (Some("Window"), Some("performClose:"))
    );
}

#[test]
fn every_item_has_a_title_and_an_id_of_its_own() {
    // What Rune's `set_menu` refuses a whole bar for.
    let keys = Keymap::default();
    let mut ids = std::collections::BTreeSet::new();
    for (_, entry) in flat(&keys, MenuState::default()) {
        if let Entry::Item { action, title, .. } = entry {
            assert!(!title.trim().is_empty(), "{action:?} has a title");
            assert!(ids.insert(format!("{action:?}")), "{action:?} id is unique");
        }
    }
}

#[test]
fn a_bar_the_app_has_not_taken_yet_is_offered_again() {
    let app = rune::App::new(crate::app_spec((800.0, 500.0), (800.0, 500.0)));
    let mut desk = crate::test_support::window();
    desk.machines.window = Some(app.handle());
    // No loop runs it: Rune says so, and the next poll tries again.
    desk.sync_menu();
    assert!(desk.features.menu_bar.shown.is_none());
    // The window reports placements; only full screen changes the bar.
    assert!(!desk.window_placed(rune::WindowPlacement::default()));
    let full = rune::WindowPlacement {
        full_screen: true,
        ..rune::WindowPlacement::default()
    };
    assert!(desk.window_placed(full), "full screen changes the bar");
    assert!(desk.menu_state().full_screen);
}

#[test]
fn the_palette_offers_developer_commands_only_in_developer_mode() {
    for phone in [false, true] {
        let mut desk = crate::test_support::window().with_phone(phone);
        for (query, action) in [("toml", Shortcut::CopyConfig), ("galaxy", Shortcut::Galaxy)] {
            desk.features.keys = keymap(&[("cmd+k", &crate::keys::command_id(action))]);
            desk.palette_query = rune::TextEdit::new(query);
            let target = crate::palette::Target::Action(action);
            for enabled in [false, true] {
                desk.developer_mode = enabled;
                let offered = desk
                    .palette_hits()
                    .iter()
                    .any(|hit| hit.item.target == target);
                assert_eq!(offered, enabled, "{query}, phone={phone}");
                let bound = desk
                    .shortcut_catalog()
                    .iter()
                    .any(|item| item.target == target);
                assert_eq!(bound, enabled, "rebound {query}, phone={phone}");
            }
        }
    }
}
