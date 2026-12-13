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
fn terminal_header_returns_to_the_same_conversation_without_opening_sessions() {
    let (replica, mut rt) = phone_window(true);
    assert!(open_from_sessions(&mut rt));
    assert!(rt.find("phone-add").is_none());
    let terminal = rt.find("opencode-open-terminal").expect("Terminal");
    tap(&mut rt, terminal);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    let conversation = rt.find("opencode-return").expect("OpenCode");
    tap(&mut rt, conversation);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.state.phone_page().is_none());
    crate::test_support::no_terminal_input(&rt.state);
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
    rt.update(|d, _| d.close_phone_navigation());
    settle(&mut rt);
    assert!(rt.find("opencode-return").is_none());
}

fn search(rt: &mut Runtime<Desk>, query: &str) {
    sessions(rt);
    let field = rt.find("phone-session-query").expect("search");
    tap(rt, field);
    for ch in query.chars() {
        rt.update(|d, tx| d.soft(&Soft::Char(ch), tx));
    }
    settle(rt);
}

#[test]
fn searching_before_first_use_opens_the_conversation_without_dismissing_search_first() {
    let (_replica, mut rt) = phone_window(false);
    search(&mut rt, "OpenCode");
    let at = rt.find("opencode-entry").expect("enable in search");
    tap(&mut rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.state.phone_page().is_none());
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn searching_without_a_native_id_explains_how_to_connect() {
    let (replica, mut rt) = phone_window(false);
    list_agent_on(&replica.client, &replica.terminal, "opencode", "");
    search(&mut rt, "opencode");
    assert!(texts(&rt).contains("@phux/opencode"));
    assert!(rt.find("opencode-entry").is_none());
    assert!(agent_row(&rt).is_none());
}

#[test]
fn sessions_finds_a_renamed_conversation_by_its_timeline_type() {
    let (replica, mut rt) = phone_window(true);
    list_agent(&replica.client, &replica.terminal, "opencode");
    search(&mut rt, "opencode embed");
    let at = agent_row(&rt).expect("OpenCode timeline titled Embed the timeline");
    tap(&mut rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
}
