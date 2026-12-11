//! Discovering conversations in Sessions, before and after first use.

use super::*;

#[test]
fn first_use_opens_the_current_conversation_and_respects_opt_out() {
    for native in [false, true] {
        let (_replica, mut rt) = phone_window_on(endpoint_server(), false, native, &[]);
        sessions(&mut rt);
        let at = rt.find("opencode-entry").expect("first-use action");
        tap(&mut rt, at);
        assert_eq!(rt.state.shown_resource(), Some(&agent()));
        assert!(rt.state.phone_page().is_none());
        let lab = phux_config_core::labs::lab(OPENCODE_TIMELINE).expect("registered lab");
        rt.update(|d, _| d.toggle_lab(lab));
        sessions(&mut rt);
        assert!(rt.find("opencode-entry").is_none());
        assert!(agent_row(&rt).is_none());
    }
}

#[test]
fn enabling_with_two_conversations_leaves_the_choice_in_sessions() {
    let more = [(ResourceId::local(73), "opencode", "other")];
    let (replica, mut rt) = phone_window_on(endpoint_server(), false, true, &more);
    sessions(&mut rt);
    let at = rt.find("opencode-entry").expect("first-use action");
    tap(&mut rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(agent_row(&rt).is_some());
    assert!(rt.find("opencode-entry").is_none());
}

#[test]
fn sessions_finds_a_renamed_conversation_by_its_timeline_type() {
    let (replica, mut rt) = phone_window(true);
    list_agent(&replica.client, &replica.terminal, "opencode");
    sessions(&mut rt);
    let field = rt.find("phone-session-query").expect("search");
    tap(&mut rt, field);
    for ch in "opencode embed".chars() {
        rt.update(|d, tx| d.soft(&Soft::Char(ch), tx));
    }
    settle(&mut rt);
    let at = agent_row(&rt).expect("OpenCode timeline titled Embed the timeline");
    tap(&mut rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
}
