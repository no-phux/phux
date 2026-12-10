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
        rt.accessibility_action(key, rune::accesskit::Action::Focus, None),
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
