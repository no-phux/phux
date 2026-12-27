//! Settings navigation, persistence and search use the real Rune runtime.

use rune::{Key, KeyEvent};

use super::super::Settings;
use super::*;

fn settings_desk() -> Desk {
    let mut desk = crate::test_support::window();
    desk.settings_open = true;
    desk
}

fn event(key: Key) -> KeyEvent {
    crate::keys::plain(key)
}

fn click(runtime: &mut Runtime<Desk>, key: &str) {
    assert!(
        runtime.accessibility_action(key, Action::Click, None),
        "{key}"
    );
    runtime.frame(0.0);
}

#[test]
fn category_navigation_search_clear_and_no_results_are_real_controls() {
    let mut runtime = runtime(settings_desk());
    click(&mut runtime, "settings-terminal");
    assert!(runtime.find("set-smooth-scroll").is_some());
    assert!(runtime.find("settings-theme").is_none());
    runtime.update(|d, _| d.settings_ui.query = rune::TextEdit::new("sMoOtH"));
    runtime.frame(0.0);
    assert!(
        runtime.find("set-smooth-scroll").is_some(),
        "descriptions are searched without case"
    );
    assert!(runtime.find("text-size").is_none());
    runtime.update(|d, _| d.settings_ui.query = rune::TextEdit::new("no-such-preference"));
    runtime.frame(0.0);
    assert!(runtime.find("settings-no-results").is_some());
    click(&mut runtime, "settings-clear");
    assert!(runtime.find("text-size").is_some());
    runtime.update(|d, _| d.settings_ui.query = rune::TextEdit::new("System"));
    runtime.frame(0.0);
    assert!(
        runtime.find("settings-theme").is_some(),
        "current values search across categories"
    );
}

#[test]
fn arrows_outside_a_control_never_change_the_theme() {
    let mut runtime = runtime(settings_desk());
    let before = runtime.state.settings.theme;
    for key in [Key::Left, Key::Right, Key::Up, Key::Down] {
        runtime.key(event(key));
    }
    assert_eq!(runtime.state.settings.theme, before);
}

#[test]
fn useful_search_aliases_find_real_controls_without_changing_preferences() {
    let mut runtime = runtime(settings_desk());
    let before = runtime.state.settings.clone();
    let font_size = runtime.state.settings.font_size;
    for (query, key) in [
        ("font", "text-size"),
        ("zoom", "text-size"),
        ("typography", "text-size"),
        ("colors", "settings-theme"),
        ("colours", "settings-theme"),
    ] {
        runtime.update(|d, _| d.settings_ui.query = rune::TextEdit::new(query));
        runtime.frame(0.0);
        assert!(runtime.find(key).is_some(), "{query} finds {key}");
    }
    assert_eq!(runtime.state.settings, before);
    assert_eq!(runtime.state.settings.font_size, font_size);
}

#[test]
fn each_level_keeps_its_scroller_clears_search_and_restores_the_phone_list() {
    let mut phone = settings_desk();
    assert_eq!(phone.settings_scroller(), "settings-content");
    phone.settings_category(Category::Terminal);
    assert_eq!(phone.settings_scroller(), Category::Terminal.scroller());
    phone.settings_ui.query = rune::TextEdit::new("clipboard");
    phone.settings_ui.query.focused = true;
    phone.settings_back();
    assert_eq!(phone.settings_ui.category, None);
    assert_eq!(phone.settings_scroller(), "settings-content");
    assert!(phone.settings_ui.query.text.is_empty());
    assert!(!phone.settings_ui.query.focused);
    let left = phone.settings_ui.list_scroll.get();
    assert_eq!(phone.settings_ui.restore_list, Some(left));
    let mut runtime = runtime(phone);
    runtime.update(crate::desk::Desk::restore_settings_list);
    assert!(runtime.state.settings_ui.restore_list.is_none());
}

#[test]
fn theme_palette_returns_to_settings_on_accept_and_cancel() {
    let mut desk = settings_desk();
    desk.settings_category(Category::Appearance);
    let mut runtime = runtime(desk);
    let before = runtime.state.settings.theme;
    click(&mut runtime, "settings-theme");
    assert!(runtime.state.palette_open);
    assert!(!runtime.state.settings_open);
    runtime.update(|d, _| {
        d.palette_query = rune::TextEdit::new("Nord");
        d.palette_edited();
    });
    assert_eq!(runtime.state.settings.theme, crate::theme::find("nord"));
    runtime.update(|d, tx| {
        d.palette_key(&event(Key::Escape), tx);
    });
    assert_eq!(runtime.state.settings.theme, before);
    assert!(runtime.state.settings_open);
    runtime.frame(0.0);
    click(&mut runtime, "settings-theme");
    runtime.update(|d, tx| {
        d.palette_query = rune::TextEdit::new("Nord");
        d.palette_edited();
        d.palette_run(None, tx);
    });
    assert!(runtime.state.settings_open);
    assert_eq!(
        runtime.state.prefs.get::<String>("theme").as_deref(),
        Some("nord")
    );
    runtime.state.choose_theme(None);
    assert_eq!(
        runtime.state.prefs.get::<String>("theme").as_deref(),
        Some("")
    );
    assert_eq!(Settings::load(&runtime.state.prefs).theme, None);
    assert_eq!(
        Settings::load(&Prefs::memory()).theme,
        crate::theme::omarchy()
    );
}

/// Option as Meta was a switch: a saved `true` is Both, `false` Off.
#[test]
fn a_saved_option_as_meta_switch_reads_as_the_choice() -> Result<(), Box<dyn std::error::Error>> {
    use phux_config_core::rune::OptionAsMeta;
    let mut prefs = Prefs::memory();
    for (saved, keys) in [(true, OptionAsMeta::Both), (false, OptionAsMeta::Off)] {
        prefs.set("option_as_meta", &saved)?;
        assert_eq!(Settings::load(&prefs).option_as_meta, keys);
    }
    prefs.set("option_as_meta", "right")?;
    assert_eq!(Settings::load(&prefs).option_as_meta, OptionAsMeta::Right);
    Ok(())
}

#[test]
fn preferences_persist_immediately_and_font_limits_remain() {
    let mut desk = settings_desk();
    assert!(!desk.settings.confirm_close);
    desk.toggle_notifications();
    desk.toggle_smooth_scroll();
    desk.toggle_confirm_close();
    let saved = Settings::load(&desk.prefs);
    assert_eq!(saved.notifications, desk.settings.notifications);
    assert_eq!(saved.smooth_scroll, desk.settings.smooth_scroll);
    assert_eq!(saved.confirm_close, desk.settings.confirm_close);
    desk.zoom(Some(100.0));
    assert_eq!(desk.settings.font_size, MAX_FONT_SIZE);
    assert_eq!(desk.prefs.get::<f32>("font_size"), Some(MAX_FONT_SIZE));
    desk.zoom(Some(-10.0));
    assert_eq!(desk.settings.font_size, MIN_FONT_SIZE);
}

#[test]
fn soft_search_is_synchronous_and_cannot_outlive_its_field() {
    let mut desk = settings_desk();
    desk.settings_category(Category::Terminal);
    desk.settings_ui.query.focused = true;
    let mut runtime = runtime(desk);
    runtime.update(|d, tx| d.settings_soft(&event(Key::Text("copy".into())), tx));
    assert_eq!(runtime.state.settings_ui.query.text, "copy");
    runtime.update(|d, tx| d.settings_soft(&event(Key::Backspace), tx));
    assert_eq!(runtime.state.settings_ui.query.text, "cop");
    runtime.update(|d, tx| d.settings_soft(&event(Key::Escape), tx));
    assert!(runtime.state.settings_ui.query.text.is_empty());
    runtime.update(|d, tx| d.settings_soft(&event(Key::Enter), tx));
    assert!(!runtime.state.settings_search_focused());
    runtime.update(|d, tx| d.settings_soft(&event(Key::Text("must not arrive".into())), tx));
    assert!(runtime.state.settings_ui.query.text.is_empty());
    runtime.frame(0.0);
    runtime.key(event(Key::Escape));
    runtime.frame(0.0);
    assert!(runtime.state.settings_ui.category.is_none());
    assert!(runtime.state.settings_open);
    runtime.key(event(Key::Escape));
    runtime.frame(0.0);
    assert!(!runtime.state.settings_open);
}

#[test]
fn config_file_keys_win_and_cannot_be_changed_in_the_app() {
    let mut desk = crate::test_support::settings_window();
    desk.file = phux_config_core::RuneCfg {
        smooth_scroll: Some(false),
        theme: Some(String::new()),
        ..Default::default()
    };
    desk.settings = Settings::load(&desk.prefs).over(&desk.file);
    assert!(!desk.settings.smooth_scroll);
    assert_eq!(desk.settings.theme, None);
    desk.toggle_smooth_scroll();
    assert!(!desk.settings.smooth_scroll, "the file owns this switch");
    assert_eq!(desk.prefs.get::<bool>("smooth_scroll"), None);
    // A key the file leaves alone is still the app's to remember.
    desk.toggle_confirm_close();
    assert_eq!(desk.prefs.get::<bool>("confirm_close"), Some(true));
}

/// Text size and font take the same path as every other key: the file over the saved choice, held to
/// the saved choice's range.
#[test]
fn appearance_keys_in_the_file_win_over_saved_choices() {
    let mut desk = crate::test_support::settings_window();
    desk.zoom(Some(15.0));
    assert_eq!(Settings::load(&desk.prefs).font_size, 15.0);
    desk.file = phux_config_core::RuneCfg {
        font_size: Some(99.0),
        font_family: Some("Berkeley Mono".into()),
        ..Default::default()
    };
    desk.settings = Settings::load(&desk.prefs).over(&desk.file);
    let s = &desk.settings;
    assert_eq!(s.font_size, MAX_FONT_SIZE, "held to the zoom range");
    assert_eq!(s.font_family, "Berkeley Mono");
}

/// A stray close cannot end an agent: its terminal asks first until the
/// setting is chosen, and turning it off by hand stops the asking.
#[test]
fn closing_an_agents_terminal_asks_until_the_setting_is_chosen() {
    use phux_client_core::layout::wire::HandleMap;
    use phux_client_runtime::control::{AgentSessionDescriptor, Topology};
    use phux_protocol::ids::ResourceId;

    let (agent, shell) = (ResourceId::local(1), ResourceId::local(2));
    let mut desk = settings_desk();
    desk.connection.topology = Some(Topology {
        sessions: Vec::new(),
        resources: Vec::new(),
        panes: Vec::new(),
        agent_sessions: vec![AgentSessionDescriptor {
            id: ResourceId::local(9),
            parent: Some(agent.clone()),
            provider: None,
            native_id: None,
            state: None,
        }],
        documents: Vec::new(),
        satellite_sessions: Vec::new(),
        reachable_satellites: Vec::new(),
        unreachable_satellites: Vec::new(),
        focused_session: 0,
        focused_pane: shell.clone(),
        authority: None,
        inbox: None,
        handles: HandleMap::new(),
    });
    assert!(desk.asks_to_close(&agent) && !desk.asks_to_close(&shell));
    desk.toggle_confirm_close();
    assert!(
        desk.asks_to_close(&agent) && desk.asks_to_close(&shell),
        "on"
    );
    desk.toggle_confirm_close();
    assert!(!desk.asks_to_close(&agent), "turned off by hand");
}

/// Output nobody has seen is not lost to a stray close: it asks until seen.
#[test]
fn closing_a_terminal_with_unseen_output_asks_until_it_is_seen() {
    use phux_protocol::ids::ResourceId;
    use phux_protocol::wire::frame::PaneUnseen;

    let shell = ResourceId::local(2);
    let mut desk = settings_desk();
    assert!(!desk.asks_to_close(&shell), "nothing to lose");
    desk.activities.marked(&shell, Some(PaneUnseen::Output));
    assert!(desk.asks_to_close(&shell), "printed off screen");
    desk.activities.seen(&shell);
    assert!(!desk.asks_to_close(&shell), "seen");
    desk.activities.marked(&shell, Some(PaneUnseen::Output));
    desk.toggle_confirm_close();
    desk.toggle_confirm_close();
    assert!(!desk.asks_to_close(&shell), "turned off by hand");
}

#[test]
fn the_general_palette_previews_a_highlighted_theme_and_puts_it_back() {
    let mut runtime = runtime(settings_desk());
    let before = runtime.state.settings.theme;
    let search = |d: &mut Desk, query: &str| {
        d.palette_query = rune::TextEdit::new(query);
        d.palette_edited();
    };
    // Typing never previews; moving onto the theme row does.
    let settle_on_top = |d: &mut Desk, tx: &mut rune::Tx| {
        d.palette_key(&event(Key::Down), tx);
        d.palette_key(&event(Key::Up), tx);
    };
    runtime.update(|d, _| {
        d.open_palette(crate::palette::Mode::All);
        search(d, "Theme: Nord");
    });
    assert_eq!(runtime.state.settings.theme, before, "typing kept it");
    runtime.update(settle_on_top);
    assert_eq!(runtime.state.settings.theme, crate::theme::find("nord"));
    // Typing again shows the theme the palette opened with.
    runtime.update(|d, _| search(d, "New Terminal"));
    assert_eq!(runtime.state.settings.theme, before);
    runtime.update(|d, tx| {
        search(d, "Theme: Nord");
        settle_on_top(d, tx);
        d.palette_key(&event(Key::Escape), tx);
    });
    assert_eq!(runtime.state.settings.theme, before);
    runtime.update(|d, tx| {
        d.open_palette(crate::palette::Mode::All);
        search(d, "Theme: Nord");
        d.palette_run(None, tx);
    });
    assert_eq!(runtime.state.settings.theme, crate::theme::find("nord"));
}
