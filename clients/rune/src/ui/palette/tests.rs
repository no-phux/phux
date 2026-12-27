//! The palette's rows, keyboard cursor, and mode-specific text.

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

/// The field keeps the keys, so a reader hears each row the arrows pick
/// through the field's active descendant.
#[test]
fn the_search_field_names_the_picked_row_for_a_screen_reader() {
    let mut rt = palette(true, true);
    for row in ["palette-row-0", "palette-row-1"] {
        rt.key(crate::keys::plain(rune::Key::Down));
        rt.frame(0.0);
        let tree = rt.accessibility_json();
        let field = crate::ui::keyed(&tree, "palette-query").expect("the field");
        assert!(!field["controls"].is_null(), "{field}");
        assert_eq!(field["activeDescendant"], row);
    }
}

/// Each result is an option with a name and an action.
#[test]
fn a_screen_reader_hears_each_result_named() {
    let rt = palette(true, true);
    let tree = rt.accessibility_json();
    let list = crate::ui::keyed(&tree, "palette-results").expect("the results");
    assert_eq!(list["role"], "list-box", "{list}");
    assert_eq!(list["name"], "Results", "{list}");
    let rows: Vec<_> = (0..)
        .map_while(|index| crate::ui::keyed(&tree, &crate::ui::element_keys::palette_row(index)))
        .collect();
    assert!(rows.len() > 1, "{tree}");
    for row in rows {
        assert_eq!(row["role"], "list-box-option", "{row}");
        assert!(row["name"].as_str().is_some_and(|name| !name.is_empty()));
        let actions = row["actions"].as_array().expect("actions");
        assert!(actions.iter().any(|action| action == "click"), "{row}");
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
