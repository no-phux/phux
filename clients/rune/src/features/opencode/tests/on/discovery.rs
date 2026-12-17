//! Desktop discovery and switching before any explicit settings choice.

use super::*;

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
