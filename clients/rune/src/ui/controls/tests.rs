//! What a screen reader hears from the window's own controls.

use rune::{Env, Runtime};

use crate::desk::Desk;
use crate::keys::Shortcut;

fn window() -> (Runtime<Desk>, rune::rune_json::Value) {
    let desk = crate::test_support::window();
    let mut rt =
        crate::test_support::runtime(desk, crate::ui::view, (1100.0, 720.0), Env::new(true, 2.0));
    rt.frame(0.0);
    let tree = rt.accessibility_json();
    (rt, tree)
}

fn node<'a>(tree: &'a rune::rune_json::Value, key: &str) -> &'a rune::rune_json::Value {
    crate::ui::keyed(tree, key).unwrap_or_else(|| panic!("no {key} in {tree}"))
}

/// A control with a chord says it as its help, after its name, as a Mac
/// menu shows it: "New Pane (⌘T)".
#[test]
fn a_control_with_a_chord_says_it_after_its_name() {
    let (rt, tree) = window();
    let map = &rt.state.features.keys;
    for (key, words, action) in [
        ("new-terminal", "New Pane", Shortcut::NewTerminal),
        ("new-session", "New Session", Shortcut::NewSession),
        ("settings-button", "Settings", Shortcut::Settings),
        ("sidebar-search", "Command palette", Shortcut::Palette),
    ] {
        let hint = map.hint(action);
        assert!(!hint.is_empty(), "{key} has a chord");
        let control = node(&tree, key);
        assert_eq!(
            control["description"],
            format!("{words} ({hint})"),
            "{control}"
        );
        assert_eq!(control["shortcut"], hint, "{control}");
    }
}

/// The band over the terminal is a named toolbar, and its sidebar button
/// says whether the sidebar is shown.
#[test]
fn the_toolbar_is_named_and_the_sidebar_toggle_says_its_state() {
    let (mut rt, tree) = window();
    assert_eq!(node(&tree, "titlebar")["name"], "Toolbar");
    let state = |tree: &rune::rune_json::Value| {
        let toggle = node(tree, "sidebar-toggle");
        let states = toggle["states"].to_string();
        (
            states.contains("\"checked\""),
            states.contains("\"unchecked\""),
        )
    };
    let shown = rt.state.sidebar_shown();
    assert_eq!(state(&tree), (shown, !shown));
    rt.update(|d, _| d.toggle_sidebar());
    rt.frame(1.0);
    assert_eq!(state(&rt.accessibility_json()), (!shown, shown));
}
