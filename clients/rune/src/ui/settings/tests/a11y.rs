//! Rune owns repeated switch-label suppression; descriptions stay explicit.
use super::*;
use crate::ui::keyed;

#[test]
fn desktop_search_reports_scope_and_restores_the_current_category() {
    let mut rt = runtime((520.0, 360.0), false);
    crate::test_support::drive::settle_frames(&mut rt, 2, 1.0);
    let before = rect(&rt, "settings");
    let current = |rt: &Runtime<Desk>| {
        let tree = rt.accessibility_json();
        Category::ALL
            .into_iter()
            .filter(|category| {
                keyed(&tree, category.key())
                    .is_some_and(|node| node["description"] == "Current category")
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(current(&rt), [Category::Appearance]);
    assert!(rt.accessibility_action("settings-query", Action::Focus, None));
    rt.key(crate::keys::plain(Key::Text("a".into())));
    crate::test_support::drive::settle_frames(&mut rt, 2, 1.0);
    assert!(current(&rt).is_empty());
    let matches = entries::matching(&rt.state);
    assert!(matches.len() > 1);
    let count: usize = matches.iter().map(|(_, rows)| rows.len()).sum();
    let status = crate::ui::element(&rt, "settings-result-count");
    assert_eq!(status.role, "status");
    assert_eq!(
        status.text,
        Some(format!("{count} results in {} categories", matches.len()))
    );
    assert!(crate::ui::element(&rt, "settings-query").focused);
    rt.update(Desk::clear_settings_search);
    crate::test_support::drive::settle_frames(&mut rt, 2, 1.0);
    assert_eq!(current(&rt), [Category::Appearance]);
    assert!(!crate::ui::shows(&rt, "results in"));
    assert_eq!(rect(&rt, "settings"), before);
}

#[test]
fn terminal_subheadings_are_desktop_only_and_disappear_during_search() {
    for phone in [false, true] {
        let mut rt = runtime((640.0, 720.0), phone);
        rt.update(|d, tx| {
            d.settings_category(Category::Terminal);
            tx.instant();
        });
        rt.frame(1.0);
        let headings = |rt: &Runtime<Desk>| {
            rt.elements()
                .into_iter()
                .filter(|e| e.role == "heading")
                .filter_map(|e| e.text)
                .collect::<Vec<_>>()
        };
        let titles = headings(&rt);
        for title in [
            "Colours and contrast",
            "Cursor and display",
            "Selection and closing",
        ] {
            assert_eq!(
                titles.iter().filter(|t| *t == title).count(),
                usize::from(!phone)
            );
        }
        // A phone always copies a hold's selection: it has no ⌘C.
        assert_eq!(rt.find("set-copy-select").is_some(), !phone);
        rt.update(|d, tx| {
            d.settings_ui.query = rune::TextEdit::new("confirm before closing");
            tx.instant();
        });
        rt.frame(1.0);
        assert!(rt.find("set-confirm-close").is_some());
        assert!(!crate::ui::shows(&rt, "Selection and closing"));
        assert_eq!(rt.find("settings-result-count").is_some(), !phone);

        rt.update(Desk::clear_settings_search);
        crate::test_support::drive::settle_frames(&mut rt, 2, 1.0);
        assert_eq!(headings(&rt), titles);
        assert!(rt.find("settings-result-count").is_none());
    }
}

#[test]
fn native_predictive_echo_explains_its_default_and_disables_a_legacy_opt_in() {
    for (source, expected, count) in [
        ("", false, "1 on"),
        ("[experimental]\npredictive-echo = true", true, "2 on"),
        ("[labs]\nopencode-timeline = false", false, "0 on"),
    ] {
        let config: phux_config_core::ClientConfig = toml::from_str(source).unwrap();
        let echo = config.predictive_echo();
        let mut rt = runtime((393.0, 852.0), true);
        rt.update(|d, tx| {
            d.native = Some(crate::mobile::Platform::test());
            d.adopt_labs(config.developer.mode, config.labs, echo);
            tx.instant();
        });
        rt.frame(1.0);
        let tree = rt.accessibility_json();
        let category = keyed(&tree, "settings-labs").unwrap();
        assert_eq!(category["value"], count);
        rt.update(|d, tx| {
            d.settings_category(Category::Labs);
            tx.instant();
        });
        rt.frame(1.0);
        let tree = rt.accessibility_json();
        let key = "set-lab-predictive-echo";
        let switch = keyed(&tree, key).unwrap();
        assert_eq!(switch["role"], "switch");
        let detail = switch["description"].as_str().unwrap();
        assert!(detail.contains("Off by default on this phone"));
        assert!(detail.contains("show text a program hides"));
        assert!(
            switch["states"]
                .as_array()
                .unwrap()
                .contains(&rune::rune_json::json!(if expected {
                    "checked"
                } else {
                    "unchecked"
                }))
        );
        assert!(rt.accessibility_action(key, Action::Click, None));
        rt.frame(1.0);
        assert_eq!(rt.state.predictive_echo, Some(!expected));
    }
}

#[test]
fn bypane_companion_lab_is_opt_in_and_has_an_accessible_switch() {
    let mut rt = runtime((393.0, 852.0), true);
    rt.update(|d, tx| {
        d.native = Some(crate::mobile::Platform::test());
        d.settings_category(Category::Labs);
        tx.instant();
    });
    rt.frame(1.0);
    let key = "set-lab-bypane-companion";
    let tree = rt.accessibility_json();
    let switch = keyed(&tree, key).expect("bypane Labs switch");
    assert_eq!(switch["role"], "switch");
    assert_eq!(switch["name"], "bypane companion");
    assert!(
        switch["states"]
            .as_array()
            .unwrap()
            .contains(&rune::rune_json::json!("unchecked"))
    );
    assert!(rt.accessibility_action(key, Action::Click, None));
    rt.frame(1.0);
    assert!(
        rt.state
            .labs
            .enabled(phux_config_core::labs::BYPANE_COMPANION)
    );
    assert!(rt.accessibility_action(key, Action::Click, None));
    rt.frame(1.5);
    assert!(
        !rt.state
            .labs
            .enabled(phux_config_core::labs::BYPANE_COMPANION)
    );
}

#[test]
fn settings_switches_expose_one_name_and_keep_description_state_and_action() {
    for (phone, size) in [(false, (520.0, 360.0)), (true, (393.0, 852.0))] {
        let mut rt = runtime(size, phone);
        rt.update(|d, tx| {
            d.settings_ui.category = Some(Category::Terminal);
            tx.instant();
            tx.scroll_into_view("set-confirm-close");
        });
        rt.frame(1.0);
        rt.frame(1.0);
        let tree = rt.accessibility_json();
        let node = keyed(&tree, "set-confirm-close").unwrap();
        assert_eq!(node["role"], "switch");
        assert_eq!(node["name"], "Confirm before closing");
        assert_eq!(
            tree.to_string()
                .matches("\"name\":\"Confirm before closing\"")
                .count(),
            1
        );
        let detail = "Ask before closing a pane or tab that's still running something. \
                      Until you choose, only a pane an agent runs in asks.";
        assert_eq!(node["description"], detail);
        assert_eq!(tree.to_string().matches(detail).count(), 1);
        assert!(
            node["actions"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == "click")
        );
        let before = rt.state.settings.confirm_close;
        assert!(rt.accessibility_action("set-confirm-close", Action::Click, None));
        rt.frame(1.0);
        assert_eq!(rt.state.settings.confirm_close, !before);
        let tree = rt.accessibility_json();
        let node = keyed(&tree, "set-confirm-close").unwrap();
        let state = if before { "unchecked" } else { "checked" };
        assert!(
            node["states"]
                .as_array()
                .unwrap()
                .iter()
                .any(|value| value == state)
        );
    }
}

/// A blink set in milliseconds reads as the cursor blinks it: held to its
/// range, not as written.
#[test]
fn cursor_blink_says_the_phase_the_cursor_keeps() {
    let mut rt = runtime((900.0, 720.0), false);
    rt.update(|d, tx| {
        d.settings_category(Category::Terminal);
        d.settings.terminal.cursor_blink = phux_config_core::rune::CursorBlink::Millis(5000);
        tx.instant();
    });
    rt.frame(1.0);
    let tree = rt.accessibility_json();
    let row = keyed(&tree, "settings-cursor-blink").expect("the row");
    assert_eq!(row["value"], "2000 ms", "{row}");
}

#[test]
fn theme_is_one_named_button_with_its_current_value_and_help_on_both_forms() {
    for phone in [false, true] {
        let mut rt = runtime((640.0, 720.0), phone);
        rt.update(|d, tx| {
            d.settings_category(Category::Appearance);
            d.settings.theme = crate::theme::find("phux-light");
            tx.instant();
        });
        rt.frame(1.0);
        let tree = rt.accessibility_json();
        let button = keyed(&tree, "settings-theme").unwrap();
        assert_eq!(button["role"], "button");
        assert_eq!(button["name"], "Theme");
        assert_eq!(button["value"], "phux Light");
        assert_eq!(
            button["description"],
            if phone {
                "Tap a theme to keep it. Cancel restores the previous theme."
            } else {
                "System, built-in and local themes. Preview live, Return to keep, Escape to restore."
            }
        );
        assert_eq!(tree.to_string().matches("\"name\":\"Theme\"").count(), 1);
        assert!(rt.accessibility_action("settings-theme", Action::Click, None));
        rt.frame(1.0);
        assert!(rt.state.palette_open);
    }
}
