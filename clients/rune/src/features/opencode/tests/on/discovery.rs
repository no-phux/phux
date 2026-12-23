//! Desktop discovery and switching before any explicit settings choice.

use super::*;

#[test]
fn reopening_a_session_keeps_the_open_conversation_and_unsent_draft() {
    use session_view::composer::ComposerHost as _;
    let (_, mut rt, lanes) = writes::writing(true);
    writes::press(&mut rt, "prompt");
    writes::type_text(&mut rt, "keep this draft");
    let _ = lanes.taken();
    rt.update(|d, _| d.show_session("work"));
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert_eq!(rt.state.composer_edit().text, "keep this draft");
    assert!(lanes.taken().is_empty());
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn a_folded_sidebar_and_interface_size_leave_the_conversation_and_its_terminal_reachable() {
    use crate::keys::Shortcut;
    use crate::test_support::live;
    use session_view::composer::ComposerHost as _;
    let (replica, mut rt, lanes) = writes::writing(true);
    rt.update(|d, _| {
        d.settings.title_bar = phux_config_core::rune::TitleBar::Hover;
        d.set_sidebar_open(false);
    });
    settle(&mut rt);
    writes::press(&mut rt, "prompt");
    writes::type_text(&mut rt, "draft");
    let _ = lanes.taken();
    let scale = rt.zoom();
    live::press(&mut rt, Shortcut::InterfaceBigger);
    settle(&mut rt);
    assert!(rt.zoom() > scale);
    assert_eq!(rt.state.composer_edit().text, "draft");
    assert!(rt.state.composer_edit().focused);
    assert!(lanes.taken().is_empty());
    assert!(!rt.state.sidebar_shown());
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    let (x, y) = rt.find("opencode-open-terminal").unwrap();
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    let (x, y) = rt
        .find("opencode-entry")
        .expect("return without opening Sessions");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert_eq!(rt.state.composer_edit().text, "draft");
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn pane_view_floats_in_the_same_corner_with_every_toolbar_setting() {
    use phux_config_core::rune::TitleBar;
    for bar in [TitleBar::Shown, TitleBar::Hover, TitleBar::Hidden] {
        let (replica, mut rt) = window("opencode", true, true);
        rt.update(|d, _| {
            d.settings.title_bar = bar;
            d.set_sidebar_open(true);
        });
        settle(&mut rt);
        let card = crate::ui::element_keys::pane_card(&replica.terminal);
        let [left, top, width, height] = crate::ui::element(&rt, &card).rect;
        let before = rt.state.pane_area(&replica.terminal).unwrap();
        let (pill, opacity) = rt.presented("pane-mode").unwrap();
        let [x, y, w, h] = pill;
        assert!(opacity < 0.01);
        assert!(
            (left + width - x - w).abs() < h && (top - y).abs() < h,
            "{bar:?}: {pill:?}"
        );
        rt.pointer_move(x + w / 2.0, y + h / 2.0);
        settle(&mut rt);
        assert!(rt.presented("pane-mode").unwrap().1 > 0.99, "{bar:?}");
        assert_eq!(rt.state.pane_area(&replica.terminal), Some(before));
        for key in ["opencode-entry", "opencode-open-terminal"] {
            let (px, py) = rt.find(key).unwrap();
            rt.pointer_move(px, py);
            rt.pointer_down(px, py);
            rt.pointer_up(px, py);
            settle(&mut rt);
            let (after, shown) = rt.presented("pane-mode").unwrap();
            assert_eq!(after, pill);
            assert!(shown > 0.99, "{bar:?}: lost hover after {key}");
            assert_eq!(rt.state.pane_area(&replica.terminal), Some(before));
        }
        rt.pointer_move(left + width / 2.0, top + height / 2.0);
        settle(&mut rt);
        assert!(rt.presented("pane-mode").unwrap().1 < 0.01);
        crate::test_support::no_terminal_input(&rt.state);
    }
}

#[test]
fn hidden_toolbar_keeps_both_directions_in_the_same_place() {
    let (replica, mut rt) = window("opencode", true, true);
    rt.update(|d, _| {
        d.settings.title_bar = phux_config_core::rune::TitleBar::Hidden;
        d.set_sidebar_open(false);
    });
    settle(&mut rt);
    let before = crate::ui::element(&rt, "pane-mode").rect;
    for (key, expected) in [
        ("opencode-entry", agent()),
        ("opencode-open-terminal", replica.terminal),
    ] {
        let (x, y) = rt.find(key).expect(key);
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.state.shown_resource(), Some(&expected));
        assert_eq!(crate::ui::element(&rt, "pane-mode").rect, before);
        assert!(!rt.state.sidebar_shown());
    }
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn a_folded_sidebar_keeps_the_switch_in_a_bare_conversation() {
    let (_, mut rt) = timeline(true);
    rt.update(|d, _| {
        d.set_sidebar_open(false);
        d.bare = Some(crate::desk::bare::Bare::test("tui", "work"));
    });
    crate::test_support::drive::settle(&mut rt);
    assert!(!rt.state.tabs_folded());
    assert!(rt.find("sidebar-toggle").is_none());
    assert!(rt.find("opencode-open-terminal").is_some());
}

#[test]
fn a_folded_sidebar_and_opencode_fit_at_maximum_interface_size() {
    let (_, mut rt) = timeline(true);
    rt.set_viewport((520.0, 360.0), 2.0);
    rt.set_titlebar_inset(crate::DESKTOP_CHROME.titlebar_inset());
    rt.update(|d, _| {
        d.set_sidebar_open(false);
        d.set_interface_size(Some(200));
        d.connection.tabs.list = vec![crate::test_support::tab(1, true)];
    });
    crate::test_support::drive::settle_layout(&mut rt);
    assert!((rt.zoom() - 2.0).abs() < 0.001);
    for key in [
        "tab-0",
        "tab-new",
        "opencode-open-terminal",
        "settings-button",
    ] {
        let el = crate::ui::element(&rt, key);
        assert_eq!(el.rect, el.visible, "{key}");
        assert!(
            el.rect[2] >= phux_design::tokens::SPACE.pointer_min,
            "{key}"
        );
    }
    assert!(rt.find("tab-0").unwrap().1 > rt.find("settings-button").unwrap().1);
}

#[test]
fn discovery_keeps_the_terminal_name_and_both_sidebar_targets() {
    let (replica, mut rt) = window("opencode", false, true);
    let terminal = crate::ui::element_keys::sidebar_row(&replica.terminal);
    let native = crate::ui::element_keys::sidebar_row(&agent());
    let title = |rt: &Runtime<Desk>| crate::ui::element(rt, "sidebar-resource-title").text;
    let name = title(&rt);
    let slot = format!("{terminal}-slot");
    assert!(rt.find(&slot).is_some());
    rt.update(|d, _| {
        d.labs.flags.remove(OPENCODE_TIMELINE);
    });
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert_eq!(title(&rt), name);
    assert!(rt.find(&slot).is_some());
    for (key, expected) in [(&native, agent()), (&terminal, replica.terminal)] {
        let (x, y) = rt.find(key).unwrap();
        rt.pointer_down(x, y);
        rt.pointer_up(x, y);
        settle(&mut rt);
        assert_eq!(rt.state.shown_resource(), Some(&expected));
        assert_eq!(title(&rt), name);
    }
}

#[test]
fn a_paired_conversation_leaves_the_terminals_attention_visible() {
    let (replica, mut rt) = window("opencode", true, true);
    rt.update(|d, _| {
        let event =
            crate::test_support::server::agent_named(replica.terminal.clone(), "Build", "blocked");
        d.activities.apply(&event, &[]);
    });
    crate::test_support::drive::settle(&mut rt);
    let word = crate::ui::element(&rt, "row-state-word");
    let action = crate::ui::element(&rt, &crate::ui::element_keys::sidebar_row(&agent()));
    assert_eq!(word.text.as_deref(), Some("needs you"));
    assert!((word.visible[2] - word.rect[2]).abs() < 0.01);
    assert!(word.rect[0] + word.rect[2] <= action.rect[0]);
    assert!(action.visible[2] >= phux_design::tokens::SPACE.pointer_min);
}

#[test]
fn sidebar_opens_only_an_identified_conversation_by_default() {
    let (_replica, other) = window("claude", true, true);
    assert!(other.find("opencode-entry").is_none());
    let (replica, mut rt) = window("opencode", false, true);
    assert!(rt.find("opencode-entry").is_none());
    rt.update(|d, _| {
        d.labs.flags.remove(OPENCODE_TIMELINE);
    });
    settle(&mut rt);
    assert!(listed(&rt.state));
    let terminal = crate::ui::element_keys::sidebar_row(&replica.terminal);
    let native = crate::ui::element_keys::sidebar_row(&agent());
    let (tx, ty) = rt.find(&terminal).unwrap();
    let (cx, cy) = rt.find(&native).unwrap();
    assert!(tx < cx && (ty - cy).abs() < 2.0);
    let before = crate::ui::element(&rt, "pane-mode").rect;
    let (x, y) = rt.find("opencode-entry").expect("pane mode");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.find("opencode-entry").is_none());
    assert!(rt.find("opencode-open-terminal").is_some());
    assert_eq!(crate::ui::element(&rt, "pane-mode").rect, before);
}
