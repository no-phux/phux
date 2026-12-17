//! Discovering conversations in Sessions, before and after first use.

use super::*;

fn defaults(rt: &mut Runtime<Desk>) {
    rt.update(|d, _| {
        d.labs.flags.remove(OPENCODE_TIMELINE);
    });
    settle(rt);
}

#[test]
fn first_use_opens_the_current_conversation_and_respects_opt_out() {
    for native in [false, true] {
        let (_replica, mut rt) = phone_window_on(endpoint_server(), false, native, &[]);
        defaults(&mut rt);
        sessions(&mut rt);
        let at = agent_row(&rt).expect("visible without setup");
        let tree = rt.accessibility_json();
        let row = crate::ui::keyed(&tree, &phone_row()).expect("conversation stop");
        let name = row["name"].as_str().expect("spoken identity");
        assert_eq!(name, format!("{TITLE} · work · OpenCode"));
        tap(&mut rt, at);
        assert_eq!(rt.state.shown_resource(), Some(&agent()));
        assert!(rt.state.phone_page().is_none());
        assert_eq!(rt.state.labs.get(OPENCODE_TIMELINE), None);
        let lab = phux_config_core::labs::lab(OPENCODE_TIMELINE).expect("registered lab");
        rt.update(|d, _| d.toggle_lab(lab));
        sessions(&mut rt);
        assert!(rt.find("opencode-entry").is_none());
        assert!(agent_row(&rt).is_none());
    }
}

#[test]
fn a_live_title_replaces_the_placeholder_in_the_bar_and_cached_sessions() {
    let (replica, mut rt) = phone_window(true);
    list_agents_titled(
        &replica.client,
        &replica.terminal,
        &[(agent(), "opencode", NATIVE)],
        "OpenCode session",
    );
    settle(&mut rt);
    assert!(open_from_sessions(&mut rt));
    let (_writes, said) = plug(&mut rt);
    for title in ["Review reconnect", "Review retry", " "] {
        said.send(Incoming::Info(AgentInfo {
            id: NATIVE.into(),
            title: title.into(),
            ..AgentInfo::default()
        }))
        .unwrap();
        settle(&mut rt);
        let expected = if title.trim().is_empty() {
            "OpenCode session"
        } else {
            title
        };
        assert_eq!(
            rt.state.shown_place(),
            Some((expected.into(), "work".into()))
        );
        let rows = rt.state.addressable();
        assert_eq!(
            rows.iter().find(|r| r.id == agent()).unwrap().label,
            expected
        );
        assert!(rt.find(&format!("phone-place-title-{expected}")).is_some());
    }
}

#[test]
fn terminal_header_returns_to_the_same_conversation_without_opening_sessions() {
    let (replica, mut rt) = phone_window(true);
    sessions(&mut rt);
    let terminal = rt
        .find(&format!("phone-session-pane-{}", replica.terminal))
        .unwrap();
    let native = agent_row(&rt).unwrap();
    assert!(terminal.0 < native.0 && (terminal.1 - native.1).abs() < 2.0);
    tap(&mut rt, native);
    assert!(rt.find("phone-add").is_none());
    let terminal = rt.find("opencode-open-terminal").expect("Terminal");
    tap(&mut rt, terminal);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    let conversation = rt.find("opencode-entry").expect("OpenCode");
    tap(&mut rt, conversation);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.state.phone_page().is_none());
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn two_conversations_are_individually_selectable_without_setup() {
    let more = [(ResourceId::local(73), "opencode", "other")];
    let (replica, mut rt) = phone_window_on(endpoint_server(), false, true, &more);
    defaults(&mut rt);
    sessions(&mut rt);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    assert!(agent_row(&rt).is_some());
    assert!(rt.find("opencode-entry").is_none());
    rt.update(|d, _| d.close_phone_navigation());
    settle(&mut rt);
    assert!(rt.find("opencode-entry").is_none(), "ambiguous parent");
    sessions(&mut rt);
    let at = rt
        .find("phone-session-pane-@73")
        .expect("second conversation");
    tap(&mut rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&more[0].0));
    let terminal = rt.find("opencode-open-terminal").expect("shared terminal");
    tap(&mut rt, terminal);
    assert_eq!(rt.state.shown_resource(), Some(&replica.terminal));
    let back = rt
        .find("opencode-entry")
        .expect("return to the selected conversation");
    tap(&mut rt, back);
    assert_eq!(rt.state.shown_resource(), Some(&more[0].0));
    crate::test_support::no_terminal_input(&rt.state);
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
fn work_kind_finds_renamed_panes_without_mixing_in_the_other_view() {
    for (query, terminal) in [("terminal work", true), ("conversation work", false)] {
        let (replica, mut rt) = phone_window(true);
        search(&mut rt, query);
        let key = format!("phone-session-pane-{}", replica.terminal);
        assert_eq!(rt.find(&key).is_some(), terminal, "{query}");
        assert_eq!(agent_row(&rt).is_some(), !terminal, "{query}");
    }
}

#[test]
fn searching_before_first_use_opens_the_conversation_without_dismissing_search_first() {
    let (_replica, mut rt) = phone_window(false);
    defaults(&mut rt);
    search(&mut rt, "OpenCode");
    let at = agent_row(&rt).expect("conversation in search");
    tap(&mut rt, at);
    assert_eq!(rt.state.shown_resource(), Some(&agent()));
    assert!(rt.state.phone_page().is_none());
    crate::test_support::no_terminal_input(&rt.state);
}

#[test]
fn searching_without_a_native_id_explains_how_to_connect() {
    let (replica, mut rt) = phone_window(false);
    defaults(&mut rt);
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

#[test]
fn slash_dismissal_and_highlight_stay_with_the_current_conversation() {
    use super::super::writes::{key, press, type_text};

    let other = ResourceId::local(41);
    let agents = [(other.clone(), "opencode", "ses_other")];
    let (_replica, mut rt) = phone_window_on(endpoint_server(), true, false, &agents);
    let _first = open_timeline(&mut rt, &agent());
    press(&mut rt, "prompt");
    type_text(&mut rt, "/");
    assert!(rt.find("opencode-slash").is_some());
    key(&mut rt, Key::Escape, Mods::default());
    assert!(rt.find("opencode-slash").is_none());

    let _second = open_timeline(&mut rt, &other);
    press(&mut rt, "prompt");
    assert!(rt.state.composer_edit().text.is_empty());
    type_text(&mut rt, "/");
    assert!(rt.find("opencode-slash").is_some());
    key(&mut rt, Key::Down, Mods::default());
    assert_eq!(
        rt.state.composer_active_option().as_deref(),
        Some("slash-builtin.rename")
    );

    let _back = open_timeline(&mut rt, &agent());
    if !rt.state.composer_edit().focused {
        press(&mut rt, "prompt");
    }
    assert_eq!(rt.state.composer_edit().text, "/");
    key(&mut rt, Key::Tab, Mods::default());
    assert_eq!(rt.state.composer_edit().text, "/compact ");
}
