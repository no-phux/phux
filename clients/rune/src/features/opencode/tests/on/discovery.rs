//! Desktop discovery and switching before any explicit settings choice.

use super::*;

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
