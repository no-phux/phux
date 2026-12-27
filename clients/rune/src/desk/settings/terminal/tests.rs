use super::*;
use crate::desk::NoticeKind;
use crate::desk::settings::Settings;
use CursorStyle::{Bar, Block, Underline};

#[test]
fn improve_text_contrast_toggles_and_increase_contrast_raises_it() {
    let mut desk = crate::test_support::settings_window();
    assert!((desk.min_contrast(false) - 1.0).abs() < f32::EPSILON, "off");
    assert!((desk.min_contrast(true) - grid::INCREASED_CONTRAST).abs() < f32::EPSILON);
    desk.toggle_min_contrast();
    assert!((desk.min_contrast(false) - CONTRAST_ON).abs() < f32::EPSILON);
    assert_eq!(desk.prefs.get::<f32>("minimum_contrast"), Some(CONTRAST_ON));
    let t = crate::ui::Tokens::resolve(&crate::ui::tokens::Inputs::system(true));
    assert!((desk.grid_ink(&t).min_contrast - CONTRAST_ON).abs() < f32::EPSILON);
    desk.toggle_min_contrast();
    assert!(
        (desk.min_contrast(false) - 1.0).abs() < f32::EPSILON,
        "and off"
    );
}

#[test]
fn the_file_wins_and_its_keys_are_held_to_their_ranges() {
    let mut desk = crate::test_support::settings_window();
    desk.file = RuneCfg {
        minimum_contrast: Some(50.0),
        line_height: Some(9.0),
        font_weight: Some(50),
        cursor_style: Some(CursorShape::Bar),
        font_features: Some("zero, liga".into()),
        ..RuneCfg::default()
    };
    desk.settings = Settings::load(&desk.prefs).over(&desk.file);
    let terminal = &desk.settings.terminal;
    assert!((terminal.min_contrast - 21.0).abs() < f32::EPSILON);
    assert!((terminal.line_height - 2.0).abs() < f32::EPSILON);
    assert_eq!(terminal.font_weight, 100);
    assert_eq!(terminal.forced_cursor(), Some(CursorStyle::Bar));
    assert_eq!(desk.settings.font_features, "'zero' 1");
    desk.toggle_min_contrast();
    assert!((desk.settings.terminal.min_contrast - 21.0).abs() < f32::EPSILON);
    assert_eq!(desk.notice.as_ref().map(|n| n.kind), Some(NoticeKind::Info));
}

#[test]
fn the_cursor_and_its_blink_cycle() {
    let mut desk = crate::test_support::settings_window();
    let mut shapes = Vec::new();
    for _ in 0..4 {
        desk.next_cursor_style();
        shapes.push(desk.settings.terminal.forced_cursor());
    }
    assert_eq!(shapes, [Some(Block), Some(Bar), Some(Underline), None]);
    let mut phases = Vec::new();
    for _ in 0..5 {
        desk.next_cursor_blink();
        phases.push(desk.settings.terminal.blink_phase());
    }
    assert_eq!(phases, [None, Some(0.9), Some(0.6), Some(0.35), Some(0.6)]);
    desk.settings.terminal.cursor_blink = CursorBlink::Millis(5);
    assert_eq!(
        desk.settings.terminal.blink_phase(),
        Some(0.1),
        "held to 100 ms"
    );
}

#[test]
fn terminal_choice_preferences_keep_their_saved_json_shapes() {
    let mut desk = crate::test_support::settings_window();
    desk.next_padding_color();
    assert_eq!(
        desk.prefs.get::<String>("padding_color").as_deref(),
        Some("always")
    );
    desk.next_cursor_style();
    assert_eq!(
        desk.prefs.get::<String>("cursor_style").as_deref(),
        Some("block")
    );
    desk.next_cursor_blink();
    assert_eq!(
        desk.prefs.get::<String>("cursor_blink").as_deref(),
        Some("off")
    );
    let saved = Settings::load(&desk.prefs).terminal;
    assert_eq!(saved.padding, PaddingColor::Always);
    assert_eq!(saved.cursor_style, CursorShape::Block);
    assert_eq!(saved.cursor_blink, CursorBlink::Speed(BlinkSpeed::Off));
    let mut prefs = rune::prefs::Prefs::memory();
    prefs.set("cursor_blink", &500_u16).expect("a phase");
    assert_eq!(
        Settings::load(&prefs).terminal.cursor_blink,
        CursorBlink::Millis(500)
    );
}

#[test]
fn line_height_steps_refit_the_cells() {
    let mut desk = crate::test_support::settings_window();
    let before = desk.metrics().cell_h;
    desk.step_line_height(6);
    assert!(
        (desk.settings.terminal.line_height - crate::desk::phone::LINE_HEIGHT - 0.3).abs() < 1e-4
    );
    assert!(desk.metrics().cell_h > before, "taller cells");
    desk.step_line_height(100);
    assert!(
        (desk.settings.terminal.line_height - 2.0).abs() < 1e-4,
        "held"
    );
    desk.set_line_height(0.2);
    assert!((desk.settings.terminal.line_height - 1.0).abs() < 1e-4);
    desk.next_font_weight();
    assert_eq!(desk.settings.terminal.font_weight, 500);
}

#[test]
fn the_extended_palette_follows_its_switch() {
    let mut desk = crate::test_support::settings_window();
    assert!(desk.terminal_theme().extended, "on by default");
    desk.toggle_extended_palette();
    assert!(!desk.terminal_theme().extended, "xterm's palette");
}

#[test]
fn a_copied_table_names_only_what_changed() {
    let mut desk = crate::test_support::settings_window();
    let table = desk.config_table();
    assert_eq!(table.minimum_contrast, None);
    assert_eq!(table.cursor_blink, None);
    assert_eq!(table.extended_palette, None);
    desk.toggle_min_contrast();
    desk.next_cursor_blink();
    desk.toggle_extended_palette();
    desk.step_line_height(2);
    let table = desk.config_table();
    assert_eq!(table.minimum_contrast, Some(CONTRAST_ON));
    assert_eq!(
        table.cursor_blink,
        Some(CursorBlink::Speed(BlinkSpeed::Off))
    );
    assert_eq!(table.extended_palette, Some(false));
    assert_eq!(
        table.line_height,
        Some(crate::desk::phone::LINE_HEIGHT + 0.1)
    );
    let text = table.to_toml();
    let parsed = phux_config_core::loader::parse_client(&text, std::path::Path::new("c.toml"));
    assert_eq!(parsed.expect("the copy loads").rune, table);
}

#[test]
fn the_cursor_look_steps_saves_and_the_file_wins() {
    let mut desk = crate::test_support::settings_window();
    let mut thicknesses = Vec::new();
    for _ in 0..3 {
        desk.next_cursor_thickness();
        thicknesses.push(desk.settings.terminal.cursor_thickness);
    }
    assert_eq!(thicknesses, [Some(2.0), Some(3.0), None]);
    desk.next_cursor_thickness();
    desk.toggle_cursor_rounded();
    desk.toggle_cursor_smooth();
    let saved = Settings::load(&desk.prefs).terminal;
    assert_eq!(saved.cursor_thickness, Some(2.0));
    assert!(saved.cursor_rounded && saved.cursor_smooth, "saved");
    let mut table = RuneCfg::default();
    saved.table(&mut table);
    assert_eq!(table.cursor_thickness, Some(2.0));
    assert_eq!(
        (table.cursor_rounded, table.cursor_smooth),
        (Some(true), Some(true))
    );
    desk.file = RuneCfg {
        cursor_thickness: Some(9.0),
        cursor_smooth: Some(false),
        ..RuneCfg::default()
    };
    desk.settings = Settings::load(&desk.prefs).over(&desk.file);
    assert_eq!(
        desk.settings.terminal.cursor_thickness,
        Some(4.0),
        "held to 4"
    );
    desk.toggle_cursor_smooth();
    assert!(!desk.settings.terminal.cursor_smooth, "the file's");
}
