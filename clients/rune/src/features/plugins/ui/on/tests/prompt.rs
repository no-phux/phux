//! The sheet that turns a plugin on.

use super::*;

#[test]
fn the_prompt_lists_what_it_asks_for_and_denies_by_default() {
    let plugin = board(&["panes.read", "panes.focus", "actions.run"]);
    let mut rt = window(&plugin, false, true);
    assert!(rt.find("plugin-ui-prompt").is_some(), "asks first");
    assert!(ui(&rt).running.is_empty(), "no line runs before an answer");
    let words = view::prompt_words(&ui(&rt).asking[0]);
    assert_eq!(words[0], "Agent board 0.3.0");
    assert_eq!(
        words[2..],
        [
            "It can draw in the sidebar, the title bar and the palette. Its script can't read \
             your files, reach the network or start programs.",
            "It also asks to:",
            "See this session's pane titles, folders and agent states",
            "Show a pane when you press something it drew",
            "Run its own actions, which are programs, when you press something it drew",
        ]
    );
    for line in &words {
        assert!(
            crate::ui::shows(&rt, line.trim_start_matches("• ")),
            "{line}"
        );
    }

    // A plain Return, even on the focused Turn on, does nothing.
    rt.update(|_, tx| tx.focus("plugin-ui-allow", true));
    key(&mut rt, Key::Enter, Mods::default());
    key(&mut rt, Key::Text(" ".into()), Mods::default());
    assert!(ui(&rt).running.is_empty(), "plain Return allowed");
    // Escape is Not now: nothing runs, nothing asks again this run.
    key(&mut rt, Key::Escape, Mods::default());
    assert!(ui(&rt).asking.is_empty() && ui(&rt).running.is_empty());
    let found = plugin.found();
    rt.update(|d, _| d.features.plugin_ui.install(found));
    assert!(ui(&rt).asking.is_empty(), "not now holds this run");

    // ⌘↩ allows.
    let mut rt = window(&plugin, false, true);
    key(&mut rt, Key::Enter, chord());
    assert_eq!(ui(&rt).running.len(), 1);
    assert!(rt.find("plugin-ui-prompt").is_none());

    // A press allows.
    let mut rt = window(&plugin, false, true);
    click(&mut rt, "plugin-ui-allow");
    assert_eq!(ui(&rt).running.len(), 1);
}

#[test]
fn extension_health_names_the_app_as_the_permission_owner() {
    let plugin = board(&[]);
    let rt = window(&plugin, false, true);
    let reason = |plugin: &str, active: &[&str]| {
        let active = active.iter().map(|id| (*id).to_owned()).collect();
        super::super::health::permission_state(&rt.state, plugin, &active).2
    };
    assert_eq!(
        reason("test.board", &[]),
        "Phux UI permission owner: explicit approval pending; not instantiated."
    );
    for line in [
        reason("test.board", &["test.board"]),
        reason("unknown", &[]),
    ] {
        assert!(line.starts_with("Phux UI "), "{line}");
    }
}
