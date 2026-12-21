//! The palette's rows, keyboard cursor, and mode-specific text.

mod visibility;

use rune::{Env, Runtime};

use crate::desk::Desk;

fn palette(dark: bool, phone: bool) -> Runtime<Desk> {
    let mut desk = crate::test_support::window();
    desk.phone = phone.then(crate::desk::phone::Phone::default);
    let size = if phone {
        (320.0, 568.0)
    } else {
        (1100.0, 720.0)
    };
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, Env::new(dark, 2.0));
    rt.on_key = Some(Desk::key);
    rt.frame(0.0);
    rt.update(|d, _| d.toggle_palette());
    rt.frame(0.0);
    rt
}

#[test]
fn rows_are_options_in_one_list_and_the_picked_row_is_selected() {
    for dark in [true, false] {
        let rt = palette(dark, false);
        let list = crate::ui::element(&rt, "palette-results");
        assert_eq!(list.role, "listbox");
        let first = crate::ui::element(&rt, "palette-row-0");
        assert_eq!(first.role, "option");
        assert!(first.label.as_deref().is_some_and(|l| !l.is_empty()));
        let tree = rt.accessibility_json();
        let text = tree.to_string();
        assert!(text.contains("palette-row-1"), "more than one row");
        assert!(first.item_selected);
        for key in ["palette-search", "palette-footer-rule"] {
            assert!(rt.find(key).is_some(), "{key}");
        }
    }
}

/// The palette's accessibility tree pins each result's role, name, state
/// and action: a terminal's row says its state's word after its title.
#[test]
fn a_screen_reader_hears_each_result_named_with_its_state_and_the_pick_selected() {
    let mut rt = crate::ui::sidebar::tests::listed(true);
    rt.on_key = Some(Desk::key);
    rt.update(|d, _| d.toggle_palette());
    rt.frame(2.0);
    let tree = rt.accessibility_json();
    let list = crate::ui::keyed(&tree, "palette-results").expect("the results");
    assert_eq!(
        (&list["role"], &list["name"]),
        (&"list-box".into(), &"Results".into())
    );
    let rows: Vec<&rune::rune_json::Value> = (0..)
        .map_while(|index| crate::ui::keyed(&tree, &crate::ui::element_keys::palette_row(index)))
        .collect();
    assert!(rows.len() > 1, "{tree}");
    for (index, row) in rows.iter().enumerate() {
        assert_eq!(row["role"], "list-box-option", "{row}");
        let selected = if index == 0 { "selected" } else { "unselected" };
        assert!(
            row["states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|s| s == selected),
            "{row}"
        );
        assert!(
            row["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|a| a == "click"),
            "{row}"
        );
    }
    let named = |name: &str| rows.iter().any(|row| row["name"] == name);
    assert!(named("pane 2, needs you"), "{tree}");
    assert!(named("pane 1, working"), "{tree}");
}

#[test]
fn the_arrows_move_the_picked_row() {
    let mut rt = palette(true, false);
    assert_eq!(rt.state.palette_picked, 0);
    rt.key(rune::KeyEvent {
        key: rune::Key::Down,
        mods: rune::Mods::default(),
    });
    rt.frame(0.0);
    assert_eq!(rt.state.palette_picked, 1, "the field keeps the arrows");
    assert!(rt.state.palette_open);
}

#[test]
fn desktop_suggestions_match_the_keyboard_list_in_order() {
    let rt = palette(true, false);
    let rows = rt.state.palette_rows();
    assert!(rows.len() < rt.state.palette_hits().len());
    for (index, hit) in rows.iter().enumerate() {
        let key = crate::ui::element_keys::palette_row(index);
        let row = crate::ui::element(&rt, &key);
        assert_eq!(row.label.as_deref(), Some(hit.item.title.as_str()));
    }
    let next = crate::ui::element_keys::palette_row(rows.len());
    assert!(rt.find(&next).is_none());
}

#[test]
fn desktop_return_hint_tracks_the_action_without_moving_focus() {
    let mut rt = palette(true, false);
    rt.update(|d, _| {
        d.palette_query.replace_text("htop -d 5");
        d.palette_edited();
    });
    for verb in ["create", "run"] {
        rt.frame(0.0);
        let hint = crate::ui::element(&rt, "palette-return");
        assert!(
            rt.elements()
                .iter()
                .any(|e| { e.path.starts_with(&hint.path) && e.text.as_deref() == Some(verb) })
        );
        assert!(rt.find("palette-move").is_some());
        assert!(crate::ui::element(&rt, "palette-query").focused);
        let tree = rt.accessibility_json();
        let query = crate::ui::keyed(&tree, "palette-query").unwrap();
        assert!(
            query["description"]
                .as_str()
                .is_some_and(|s| s.contains(verb)),
            "{query}"
        );
        rt.key(crate::keys::plain(rune::Key::Down));
    }
}

#[test]
fn desktop_context_menu_names_its_scope() {
    let mut rt = palette(false, false);
    rt.update(|d, _| {
        d.close_palette();
        d.pointer.menu = Some(rune::PointerPress { x: 420.0, y: 260.0 });
    });
    crate::test_support::drive::settle_animations(&mut rt);
    let tree = rt.accessibility_json();
    let menu = crate::ui::keyed(&tree, "context-menu").unwrap();
    assert_eq!(menu["name"], "Pane actions");
}

#[test]
fn phone_options_only_report_a_selection_after_a_keyboard_pick() {
    let mut rt = palette(true, true);
    assert!(!crate::ui::element(&rt, "palette-row-0").item_selected);
    rt.key(crate::keys::plain(rune::Key::Down));
    rt.frame(0.0);
    assert!(crate::ui::element(&rt, "palette-row-0").item_selected);
    assert!(crate::ui::element(&rt, "palette-query").focused);
}

#[test]
fn the_popup_prompt_explains_what_to_type_before_there_is_a_result() {
    let mut rt = palette(true, false);
    rt.update(|d, _| d.palette_mode = crate::palette::Mode::Popup);
    rt.frame(0.0);
    assert!(rt.find("palette-row-0").is_none());
    assert!(rt.find("palette-move").is_none());
    assert!(rt.find("palette-return").is_none());
    assert!(
        rt.elements()
            .iter()
            .any(|e| { e.text.as_deref() == Some("Type the shell command to run in a popup.") })
    );

    rt.update(|d, _| {
        d.palette_query.replace_text("pwd");
        d.palette_edited();
    });
    rt.frame(0.0);
    assert!(rt.find("palette-move").is_none());
    assert!(rt.find("palette-count").is_none());
    assert!(rt.find("palette-return").is_some());
    let query_x = crate::ui::element(&rt, "palette-query").rect[0];
    let title_x = crate::ui::element(&rt, "palette-title-0").rect[0];
    assert!((query_x - title_x).abs() < 0.5, "{query_x} vs {title_x}");
}

#[test]
fn only_chords_are_drawn_as_shortcut_text() {
    use crate::palette as rows;

    let listed = rows::items(None, &[], &[], |_| None);
    let chords =
        (listed.iter()).filter(|item| super::details_keys(item, &crate::keys::Keymap::default()));
    assert!(chords.count() > 10, "commands show their keys");
    assert!(
        rows::shortcut_items()
            .iter()
            .all(|item| super::details_keys(item, &crate::keys::Keymap::default()))
    );
    let all = rows::essential_items().pop().expect("the last row");
    let worded = [
        rows::new_session_item(None, "work").expect("a session row"),
        rows::new_worktree_item("topic").expect("a worktree row"),
        all,
    ];
    for item in worded {
        assert!(
            !super::details_keys(&item, &crate::keys::Keymap::default()),
            "{item:?}"
        );
    }
}

/// Every listed command has a glyph of its own, and none borrows the
/// terminal's prompt: a command must not read as a terminal.
#[test]
fn every_listed_command_has_its_own_glyph() {
    let listed = crate::keys::COMMANDS.iter().filter(|c| c.listed);
    for command in listed {
        let glyph = super::marks::action_mark(command.action);
        assert_ne!(
            glyph.name,
            super::icons::PROMPT.name,
            "{:?}",
            command.action
        );
        assert_ne!(
            glyph.name,
            super::icons::COMMAND.name,
            "{:?} falls back to the command key",
            command.action
        );
    }
}

/// Typing in the general list never re-themes the window mid-word (the
/// "host" → Tokyo Night Storm report); a move onto a theme row previews it.
#[test]
fn typing_in_general_palette_never_changes_theme() {
    let mut rt = palette(true, false);
    let before = rt.state.settings.theme;
    rt.update(|d, _| {
        d.palette_query.replace_text("nord");
        d.palette_edited();
    });
    rt.frame(0.0);
    let top = rt.state.palette_hits()[0].item.target.clone();
    assert_eq!(top, crate::palette::Target::Theme(Some("nord")));
    assert_eq!(rt.state.settings.theme, before, "typing kept the theme");

    rt.key(crate::keys::plain(rune::Key::Down));
    rt.key(crate::keys::plain(rune::Key::Up));
    rt.frame(0.0);
    let nord = crate::theme::find("nord");
    assert_eq!(rt.state.settings.theme, nord, "an arrow onto it previews");

    rt.update(|d, _| {
        d.palette_query.replace_text("nordx");
        d.palette_edited();
    });
    assert_eq!(rt.state.settings.theme, before, "typing again puts it back");
}

/// The field keeps the keys, so a reader hears each row ↑/↓ picks through
/// the field's active descendant: it follows the pick.
#[test]
fn the_search_field_names_the_picked_row_for_a_screen_reader() {
    let mut rt = palette(true, false);
    let active = |rt: &Runtime<Desk>| {
        let tree = rt.accessibility_json();
        let field = crate::ui::keyed(&tree, "palette-query").expect("the field");
        assert!(!field["controls"].is_null(), "{field}");
        field["activeDescendant"].as_str().map(str::to_owned)
    };
    assert_eq!(active(&rt).as_deref(), Some("palette-row-0"));
    rt.key(crate::keys::plain(rune::Key::Down));
    rt.frame(0.0);
    assert_eq!(active(&rt).as_deref(), Some("palette-row-1"));
    // A live refresh can leave fewer results without a query edit.
    rt.update(|d, _| {
        d.palette_mode = crate::palette::Mode::Popup;
        d.palette_query.replace_text("pwd");
    });
    rt.frame(0.0);
    assert!(crate::ui::element(&rt, "palette-row-0").item_selected);
    assert_eq!(active(&rt).as_deref(), Some("palette-row-0"));
    rt.update(|d, _| d.palette_query.clear());
    rt.frame(0.0);
    assert!(active(&rt).is_none_or(|key| key.is_empty()));
}

/// A phone has no keys to press, so its rows carry no Mac chords: a
/// command with one is a single line, as tall as one without.
#[test]
fn phone_rows_draw_no_chords() {
    let mut rt = palette(true, true);
    rt.update(|d, _| {
        d.palette_query.replace_text("new tab");
        d.palette_edited();
    });
    rt.frame(0.0);
    let hits = rt.state.palette_hits();
    let at = (hits.iter())
        .position(|h| {
            h.item.target == crate::palette::Target::Action(crate::keys::Shortcut::NewTerminal)
        })
        .expect("New tab is listed");
    assert!(
        super::details_keys(&hits[at].item, &rt.state.features.keys),
        "it has a chord"
    );
    let chord = hits[at].item.detail.clone();
    assert!(
        !rt.elements()
            .iter()
            .any(|e| e.text.as_deref().is_some_and(|t| t.contains(&chord))),
        "{chord} is drawn"
    );
    let row = crate::ui::element(&rt, &crate::ui::element_keys::palette_row(at)).rect;
    let line = phux_design::tokens::SPACE.touch_min;
    assert!(row[3] <= line + 0.5, "one line: {row:?}");
}

/// A chord set in `[rune.keys]` reads as a key, as the built-in one does:
/// a phone drops it and a desktop draws it in the shortcut voice (#2955).
#[test]
fn a_rebound_chord_is_drawn_as_a_key() {
    use crate::keys::{Keymap, Shortcut, command_id as id};
    let rebound = Keymap::new(
        &std::collections::BTreeMap::from([("ctrl+alt+x".to_owned(), id(Shortcut::NewTerminal))]),
        true,
    );
    let new_tab = |rt: &mut Runtime<Desk>| {
        rt.update(|d, _| {
            d.palette_query.replace_text("new tab");
            d.palette_edited();
        });
        rt.frame(0.0);
        let hits = rt.state.palette_hits();
        let at = (hits.iter())
            .position(|h| h.item.target == crate::palette::Target::Action(Shortcut::NewTerminal))
            .expect("New tab is listed");
        hits[at].item.clone()
    };
    for phone in [true, false] {
        let mut rt = palette(true, phone);
        rt.update(|d, _| d.features.keys = rebound.clone());
        let item = new_tab(&mut rt);
        assert_eq!(item.detail, rebound.hint(Shortcut::NewTerminal));
        let keys = &rt.state.features.keys;
        assert!(super::details_keys(&item, keys), "{item:?} shows a chord");
        let drawn = rt
            .elements()
            .iter()
            .any(|e| e.text.as_deref() == Some(item.detail.as_str()));
        assert_eq!(drawn, !phone, "phone {phone}: {:?}", item.detail);
    }
}

/// The last essential row says what it opens, not its own chord.
#[test]
fn the_all_shortcuts_row_keeps_its_words() {
    let mut rt = palette(true, false);
    rt.update(|d, _| d.palette_mode = crate::palette::Mode::Essentials);
    rt.frame(0.0);
    let hits = rt.state.palette_hits();
    let all = (hits.iter())
        .find(|h| h.item.title == "All Keyboard Shortcuts")
        .expect("the last essential row");
    assert_eq!(all.item.detail, "every chord");
}
