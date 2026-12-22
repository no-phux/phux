//! Discoverable session creation through touch and keyboard.
use super::*;

#[test]
fn reconnect_blocks_session_mutations_even_for_already_queued_taps() {
    use crate::desk::phone::navigation::{Held, Verb};
    let (client, mut rt) = detailed();
    open(&mut rt);
    rt.update(|d, _| d.connection.status = phux_client_runtime::control::Status::Connecting);
    settle_ticks(&mut rt);
    for key in ["phone-session-add-2", "phone-session-new"] {
        assert!(crate::ui::element(&rt, key).inert, "{key}");
    }
    let _ = client.take_outbound();
    rt.update(|d, _| {
        d.phone_held_pick(Held::Session(2), Verb::NewPane);
        d.phone_held_pick(Held::Session(2), Verb::Close);
        d.phone_create_session();
    });
    assert!(rt.state.phone_sessions_open());
    assert!(rt.state.pending.is_none());
    assert!(client.take_outbound().is_empty());
}

#[test]
fn ergonomics_session_plus_starts_a_pane_without_a_hold_and_can_be_hidden() {
    let (client, mut rt) = detailed();
    open(&mut rt);
    let _ = client.take_outbound();
    let before = rt.state.connection.pending_spawns.len();
    tap(&mut rt, "phone-session-add-2", 1.0);
    assert!(rt.state.phone_page().is_none());
    assert_eq!(rt.state.connection.pending_spawns.len(), before + 1);
    let spawn = client
        .take_outbound()
        .into_iter()
        .map(|bytes| format!("{:?}", FrameKind::decode(&bytes).unwrap().0))
        .find(|frame| frame.contains("Spawn"))
        .expect("a spawn went out");
    assert!(spawn.contains("/workspace/api"), "{spawn}");
    rt.update(|d, _| d.toggle_session_actions());
    open(&mut rt);
    assert!(rt.find("phone-session-add-2").is_none());
    assert!(rt.find("phone-session-more-2").is_some());
}

#[test]
fn ergonomics_session_plus_is_reachable_by_tab_and_activates_from_the_keyboard() {
    for key in [Key::Enter, Key::Text(" ".into())] {
        let (_, mut rt) = detailed();
        open(&mut rt);
        super::super::canvas::focus_by_tab(&mut rt, "phone-session-add-2");
        assert!(
            crate::ui::element(&rt, "phone-session-add-2").focused,
            "Tab must reach the session's New pane"
        );
        let before = rt.state.connection.pending_spawns.len();
        rt.key(crate::keys::plain(key));
        settle_ticks(&mut rt);
        assert_eq!(rt.state.connection.pending_spawns.len(), before + 1);
        assert!(rt.state.phone_page().is_none());
    }
}
