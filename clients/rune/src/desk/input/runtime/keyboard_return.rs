//! The terminal has the keyboard again once the control that had it is gone
//! or a click on it is over.

use std::sync::Arc;

use phux_client_runtime::Client;
use phux_protocol::wire::frame::FrameKind;

use super::super::Desk;
use super::*;
use crate::test_support::drive::settle_frames;

fn window() -> (Arc<Client>, rune::Runtime<Desk>) {
    let (client, mut rt) = crate::test_support::input_fixture();
    // The first thing `Desk::poll` does. The rest of it belongs to a live
    // connection, and takes the fixture's terminal away.
    rt.poll = Some(|d, _, tx| d.return_keyboard(tx));
    settle_frames(&mut rt, 4, 1.0);
    (client, rt)
}

fn click(rt: &mut rune::Runtime<Desk>, key: &str) {
    let (x, y) = rt.find(key).unwrap_or_else(|| panic!("{key}"));
    rt.pointer_down(x, y);
    settle_frames(rt, 4, 1.0);
    rt.pointer_up(x, y);
    settle_frames(rt, 4, 1.0);
}

fn focus(rt: &mut rune::Runtime<Desk>, key: &str) {
    assert!(
        rt.accessibility_action(key, rune::a11y::Action::Focus, None),
        "{key}"
    );
    settle_frames(rt, 4, 1.0);
}

fn focused(rt: &mut rune::Runtime<Desk>) -> Option<String> {
    let mut key = None;
    rt.update(|_, tx| key = tx.focused().map(str::to_owned));
    key
}

/// A space, which would press a focused control, reaches the terminal.
fn types(client: &Client, rt: &mut rune::Runtime<Desk>, after: &str) {
    assert_eq!(focused(rt), None, "{after}");
    let _ = client.take_outbound();
    rt.key(crate::keys::plain(Key::Text(" ".into())));
    settle_frames(rt, 4, 1.0);
    let keys = client
        .take_outbound()
        .iter()
        .filter(|bytes| {
            matches!(
                FrameKind::decode(bytes).unwrap().0,
                FrameKind::InputKey { .. }
            )
        })
        .count();
    assert_eq!(keys, 1, "{after}: the key reaches the terminal once");
}

#[test]
fn finishing_onboarding_by_pointer_or_key_hands_the_keyboard_back() {
    for by_key in [false, true] {
        let (client, mut rt) = window();
        rt.update(|d, _| d.onboarding.open = true);
        settle_frames(&mut rt, 4, 1.0);
        assert!(rt.state.modal().is_some());
        let skip = "onboarding-skip";
        if by_key {
            focus(&mut rt, skip);
            rt.key(crate::keys::plain(Key::Text(" ".into())));
            settle_frames(&mut rt, 4, 1.0);
        } else {
            click(&mut rt, skip);
        }
        assert!(!rt.state.onboarding.open, "by_key={by_key}");
        types(&client, &mut rt, "after onboarding");
        assert!(!rt.state.settings_open && rt.state.sidebar_shown());
    }
}

#[test]
fn a_find_bar_that_closes_hands_the_keyboard_back() {
    let (client, mut rt) = window();
    // The arrows make Rune show focus, as they do at a shell prompt.
    rt.key(crate::keys::plain(Key::Up));
    settle_frames(&mut rt, 4, 1.0);
    rt.update(|d, _| d.open_find());
    settle_frames(&mut rt, 4, 1.0);
    assert_eq!(focused(&mut rt).as_deref(), Some("find-query"));
    rt.key(crate::keys::plain(Key::Right));
    settle_frames(&mut rt, 4, 1.0);
    // What `keep_find` does when the shown pane changes: no blur of its own.
    rt.update(|d, _| d.close_find());
    settle_frames(&mut rt, 4, 1.0);
    types(&client, &mut rt, "after the find bar");
}

#[test]
fn tab_still_reaches_the_find_bars_buttons() {
    let (_client, mut rt) = window();
    rt.update(|d, _| d.open_find());
    settle_frames(&mut rt, 4, 1.0);
    rt.set_full_keyboard_access(true);
    rt.key(crate::keys::plain(Key::Tab));
    settle_frames(&mut rt, 4, 1.0);
    let reached = focused(&mut rt).expect("Tab moves on from the field");
    assert_ne!(reached, "find-query");
    settle_frames(&mut rt, 4, 1.0);
    assert_eq!(focused(&mut rt), Some(reached), "and stays");
}

/// A window whose shown terminal asks, its answers on chips over it.
fn asked() -> (Arc<Client>, rune::Runtime<Desk>, String) {
    let (client, mut rt) = window();
    let terminal_id = rt.state.connection.shown.as_ref().unwrap().resource.clone();
    rt.update(|d, _| {
        d.connection.topology = client.topology();
        d.activities.apply(
            &phux_client_runtime::control::Event::AgentAsked {
                terminal_id: terminal_id.clone(),
                question_id: "q-1".into(),
                text: "Continue?".into(),
                suggestions: vec!["yes".into(), "no".into()],
                waiting_seconds: None,
                resource: None,
            },
            &[],
        );
    });
    settle_frames(&mut rt, 4, 1.0);
    (client, rt, format!("chip-{terminal_id}-yes"))
}

#[test]
fn pressing_an_answer_chip_hands_the_keyboard_back() {
    for by_key in [false, true] {
        let (client, mut rt, chip) = asked();
        if by_key {
            focus(&mut rt, &chip);
            assert_eq!(focused(&mut rt).as_deref(), Some(chip.as_str()));
            rt.key(crate::keys::plain(Key::Text(" ".into())));
            settle_frames(&mut rt, 4, 1.0);
        } else {
            click(&mut rt, &chip);
        }
        assert!(!rt.state.inbox.answers.is_empty(), "the chip answered");
        let after = format!("after a chip, by_key={by_key}");
        // Its card stays while the answer sends; the terminal draws on.
        rt.update(|d, _| d.generation += 1);
        settle_frames(&mut rt, 4, 1.0);
        types(&client, &mut rt, &after);
        // The answer landed: the card goes.
        rt.update(|d, _| d.activities = crate::activity::Activities::default());
        settle_frames(&mut rt, 4, 1.0);
        types(&client, &mut rt, &after);
    }
}

#[test]
fn a_control_removed_under_the_keyboard_hands_it_back() {
    let (client, mut rt) = window();
    rt.update(|d, _| d.say(crate::desk::NoticeKind::Error, "Gone soon"));
    settle_frames(&mut rt, 4, 1.0);
    let close = rt
        .elements()
        .iter()
        .filter(|e| e.focusable)
        .filter_map(|e| e.key.clone())
        .find(|key| key.contains("toast"));
    let close = close.expect("the toast has a control");
    focus(&mut rt, &close);
    assert_eq!(focused(&mut rt).as_deref(), Some(close.as_str()));
    rt.update(|d, _| {
        d.dismiss_notices(|_| true);
    });
    settle_frames(&mut rt, 4, 1.0);
    types(&client, &mut rt, "after the toast");
}

#[test]
fn a_sheet_opened_from_a_focused_button_returns_to_it() {
    let (_client, mut rt) = window();
    focus(&mut rt, "settings-button");
    rt.key(crate::keys::plain(Key::Text(" ".into())));
    settle_frames(&mut rt, 4, 1.0);
    assert!(rt.state.settings_open, "Space presses the focused control");
    rt.key(crate::keys::plain(Key::Escape));
    settle_frames(&mut rt, 4, 1.0);
    assert!(!rt.state.settings_open);
    assert_eq!(focused(&mut rt).as_deref(), Some("settings-button"));
    rt.set_full_keyboard_access(true);
    rt.key(crate::keys::plain(Key::Tab));
    settle_frames(&mut rt, 4, 1.0);
    let next = focused(&mut rt).expect("Tab goes on through the chrome");
    assert_ne!(next, "settings-button");
}

/// The field walk: search, Tab to a result, change it, leave. One Escape or
/// one ⌘W closes Settings from wherever the keyboard is, and takes no pane.
#[test]
fn one_escape_or_close_chord_leaves_settings() {
    for at in ["search", "typed", "control"] {
        for close in [
            None,
            Some(Shortcut::CloseTerminal),
            Some(Shortcut::CloseTab),
        ] {
            let (client, mut rt) = window();
            rt.update(|d, _| d.toggle_settings());
            settle_frames(&mut rt, 4, 1.0);
            focus(&mut rt, "settings-query");
            if at != "search" {
                rt.key(crate::keys::plain(Key::Text("copy on".into())));
                settle_frames(&mut rt, 4, 1.0);
            }
            if at == "control" {
                rt.set_full_keyboard_access(true);
                rt.key(crate::keys::plain(Key::Tab));
                rt.key(crate::keys::plain(Key::Tab));
                settle_frames(&mut rt, 4, 1.0);
                assert_ne!(focused(&mut rt).as_deref(), Some("settings-query"));
            }
            let panes = rt.state.connection.layout.clone();
            if let Some(action) = close {
                rt.update(|d, tx| d.menu_command(action, tx));
            } else {
                rt.key(crate::keys::plain(Key::Escape));
            }
            settle_frames(&mut rt, 4, 1.0);
            assert!(!rt.state.settings_open, "{at} {close:?}");
            assert_eq!(rt.state.connection.layout, panes, "{at} {close:?}");
            types(&client, &mut rt, "after settings");
        }
    }
}

#[test]
fn new_tab_chord_from_find_bar_closes_find_and_releases_focus() {
    let (client, mut rt) = window();
    rt.update(|d, _| d.open_find());
    settle_frames(&mut rt, 4, 1.0);
    assert_eq!(focused(&mut rt).as_deref(), Some("find-query"));
    rt.key(crate::keys::plain(Key::Text("needle".into())));
    settle_frames(&mut rt, 4, 1.0);
    assert_eq!(rt.state.connection.find_query.text, "needle");

    rt.key(KeyEvent {
        key: Key::Command('t'),
        mods: Mods {
            cmd: true,
            logo: cfg!(target_os = "macos"),
            ctrl: !cfg!(target_os = "macos"),
            shift: !cfg!(target_os = "macos"),
            ..Mods::default()
        },
    });
    rt.frame(0.0);
    assert_eq!(
        rt.state.connection.pending_splits.len(),
        1,
        "NewTerminal chord queues the new tab"
    );
    assert!(rt.state.connection.find.is_none());
    assert!(!rt.state.connection.find_query.focused);
    assert_eq!(focused(&mut rt), None);

    types(&client, &mut rt, "after new tab from find");
    assert_eq!(
        rt.state.connection.find_query.text, "needle",
        "typing after NewTerminal never lands in the closed find field"
    );
}

fn organized_window() -> (Arc<Client>, rune::Runtime<Desk>) {
    let caps = crate::test_support::terminal::organized(
        phux_protocol::caps::ServerCapabilities::default(),
    );
    let replica = crate::test_support::terminal::Replica::with_capabilities(120, 40, 2, caps);
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    let mut rt =
        crate::test_support::app(desk, crate::test_support::SIZE, crate::test_support::SCALE);
    rt.on_key = Some(Desk::key);
    rt.poll = Some(|d, _, tx| d.return_keyboard(tx));
    settle_frames(&mut rt, 4, 1.0);
    (replica.client, rt)
}

#[test]
fn pane_leaving_shortcuts_from_find_bar_close_find_while_stepping_keeps_it() {
    for action in [Shortcut::SplitRight, Shortcut::NewSession] {
        let (client, mut rt) = organized_window();
        rt.update(|d, _| d.open_find());
        settle_frames(&mut rt, 4, 1.0);
        assert_eq!(focused(&mut rt).as_deref(), Some("find-query"));

        rt.update(|d, tx| d.menu_command(action, tx));
        rt.frame(0.0);
        assert!(
            rt.state.connection.find.is_none(),
            "{action:?} closes find immediately"
        );
        assert!(!rt.state.connection.find_query.focused, "{action:?}");
        assert_eq!(focused(&mut rt), None, "{action:?}");
        types(&client, &mut rt, "after pane-leaving shortcut");
    }

    // Switching to another pane in the same session closes find and blurs it
    // without waiting for a later poll.
    let (client, mut rt) = organized_window();
    let other = phux_protocol::ids::ResourceId::local(2);
    rt.update(|d, _| d.open_find());
    settle_frames(&mut rt, 4, 1.0);
    assert_eq!(focused(&mut rt).as_deref(), Some("find-query"));
    rt.update(|d, tx| {
        d.show(&other, "main");
        d.blur_closed_find(tx);
    });
    rt.frame(0.0);
    assert!(rt.state.connection.find.is_none());
    assert!(!rt.state.connection.find_query.focused);
    assert_eq!(focused(&mut rt), None);
    types(&client, &mut rt, "after switching pane from find");

    // Tabbing from the find field onto a find-bar button and pressing New Tab
    // also closes find and hands the keyboard back.
    let (client, mut rt) = window();
    rt.update(|d, _| d.open_find());
    settle_frames(&mut rt, 4, 1.0);
    rt.set_full_keyboard_access(true);
    rt.key(crate::keys::plain(Key::Tab));
    settle_frames(&mut rt, 4, 1.0);
    assert!(focused(&mut rt).is_some_and(|key| key.starts_with("find-")));
    rt.update(|d, tx| d.menu_command(Shortcut::NewTerminal, tx));
    rt.frame(0.0);
    assert!(rt.state.connection.find.is_none());
    assert_eq!(focused(&mut rt), None);
    types(&client, &mut rt, "after new tab from find button");

    // Stepping matches stays in find and keeps focus in the find field.
    let (_client, mut rt) = window();
    rt.update(|d, _| d.open_find());
    settle_frames(&mut rt, 4, 1.0);
    rt.update(|d, tx| d.menu_command(Shortcut::FindNext, tx));
    rt.frame(0.0);
    assert!(rt.state.connection.find.is_some());
    assert!(rt.state.connection.find_query.focused);
    assert_eq!(focused(&mut rt).as_deref(), Some("find-query"));
}
