//! Desktop discovery and switching before any explicit settings choice.

use super::*;

#[test]
fn sidebar_opens_only_an_identified_conversation_by_default() {
    let (_replica, other) = window("claude", true, true);
    assert!(other.find("opencode-entry").is_none());
    let (_replica, mut rt) = window("opencode", false, true);
    assert!(rt.find("opencode-entry").is_none());
    rt.update(|d, _| {
        d.labs.flags.remove(OPENCODE_TIMELINE);
    });
    settle(&mut rt);
    assert!(listed(&rt.state));
    let (x, y) = rt.find("opencode-entry").expect("sidebar shortcut");
    rt.pointer_down(x, y);
    rt.pointer_up(x, y);
    settle(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.find("opencode-entry").is_none());
    assert!(rt.find("opencode-open-terminal").is_some());
}
