//! Keys typed while the link dials back, as a phone app's does on coming
//! back from the background: they wait for it, rather than the first one
//! being lost ("echo" arriving as "cho"), and go only to the same server.

use super::*;
use crate::keys::Typed;

/// The text each key sent since the last read carries, in order.
fn keys(client: &Client) -> String {
    (sent(client).into_iter())
        .filter_map(|frame| match frame {
            FrameKind::InputKey { terminal_id, event } => {
                assert_eq!(terminal_id, terminal());
                // These ASCII fixtures count one wire frame per letter.
                assert_eq!(event.text.as_deref().map(str::len), Some(1));
                event.text
            }
            FrameKind::InputPaste { .. } => panic!("unexpected paste"),
            _ => None,
        })
        .collect()
}

fn type_text(rt: &mut rune::Runtime<Desk>, text: &str) {
    rt.update(|desk, _| desk.send_typed(&Typed::Text(text.to_owned())));
}

fn phone(hello: FrameKind) -> (Arc<Client>, rune::Runtime<Desk>) {
    let client = Arc::new(Runtime::embedded(ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }));
    let mut desk = crate::test_support::window().with_phone(true);
    desk.link.heard = true;
    desk.connection.client = Some(Arc::clone(&client));
    let env = rune::Env::new(true, 2.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (393.0, 852.0), env);
    client.with_control(ControlPlane::connection_opened);
    assert_no_typing(&client);
    inventory(&client, hello);
    poll_at(&mut rt, 1.0);
    stream(&client, 1, "before");
    poll_at(&mut rt, 1.1);
    (client, rt)
}

/// A phone showing the pane, whose link drops, takes "e" while it dials
/// back to server incarnation `server`, then "cho" once the pane streams
/// again. What the server got, and how often input was refused.
fn echo_across_a_redial(server: u8, poll_during_dial: bool) -> (String, u64) {
    let (client, mut rt) = phone(crate::wire_fixture::hello(1, false));
    client.with_control(|control| control.connection_lost(None));
    poll_at(&mut rt, 2.0);
    type_text(&mut rt, "e");
    if poll_during_dial {
        poll_at(&mut rt, 2.1);
    }
    client.with_control(ControlPlane::connection_opened);
    // Nothing went on the dead link, or before the server said hello.
    greet_as(&client, server);
    poll_at(&mut rt, 2.2);
    stream(&client, 2, "\x1b[2J\x1b[Hafter");
    poll_at(&mut rt, 2.3);
    poll_at(&mut rt, 2.4);
    let mut got = keys(&client);
    type_text(&mut rt, "cho");
    got.push_str(&keys(&client));
    (got, rt.state.input_refusals)
}

fn expect(server: u8, poll_during_dial: bool, want: (&str, u64)) -> Result<(), String> {
    let (got, refused) = echo_across_a_redial(server, poll_during_dial);
    if (got.as_str(), refused) == want {
        return Ok(());
    }
    Err(format!(
        "sent {got:?}, refused {refused} times; wanted {want:?}"
    ))
}

#[test]
fn the_first_key_typed_while_the_link_dials_back_is_not_lost() -> Result<(), String> {
    expect(1, true, ("echo", 0))
}

#[test]
fn a_key_held_for_a_server_that_restarted_is_refused_not_sent() -> Result<(), String> {
    expect(2, true, ("cho", 1))
}

#[test]
fn a_redial_between_frames_keeps_the_first_key() -> Result<(), String> {
    expect(1, false, ("echo", 0))
}

#[test]
fn a_restart_between_frames_refuses_the_first_key() -> Result<(), String> {
    expect(2, false, ("cho", 1))
}

fn counted(server: u8, token: u8, resumed: Option<u64>) -> FrameKind {
    let caps = phux_protocol::caps::ServerCapabilities::new()
        .with_typed_stream(Some([token; 16]))
        .with_typed_resumed(resumed);
    phux_wire_fixtures::HelloOk::new([server; 16], caps).build()
}

fn drop_after_ab() -> (Arc<Client>, rune::Runtime<Desk>) {
    let (client, mut rt) = phone(counted(1, 7, None));
    type_text(&mut rt, "ab");
    assert_eq!(keys(&client), "ab");
    client.with_control(|control| control.connection_lost(None));
    poll_at(&mut rt, 2.0);
    (client, rt)
}

fn resume(client: &Client, rt: &mut rune::Runtime<Desk>, hello: FrameKind) {
    client.with_control(ControlPlane::connection_opened);
    let frames = sent_without_typing(client);
    assert!(frames.iter().any(|frame| matches!(frame,
        FrameKind::Hello { client_caps, .. } if client_caps.typed_resume == Some([7; 16])
    )));
    inventory(client, hello);
    poll_at(rt, 2.2);
    stream(client, 2, "after");
    poll_at(rt, 2.3);
}

#[test]
fn the_server_count_fences_resends_ahead_of_keys_held_by_the_phone() {
    for (server, count, expected, refused) in [
        (1, Some(0), "abcd", 0),
        (1, Some(1), "bcd", 0),
        (1, Some(2), "cd", 0),
        (1, None, "cd", 0),
        (2, None, "d", 1),
    ] {
        let (client, mut rt) = drop_after_ab();
        type_text(&mut rt, "c");
        resume(&client, &mut rt, counted(server, 8, count));
        type_text(&mut rt, "d");
        assert_eq!(keys(&client), expected, "server {server}, count {count:?}");
        poll_at(&mut rt, 2.4);
        assert_no_typing(&client);
        assert_eq!(rt.state.input_refusals, refused);
        assert_eq!(
            loss(&rt),
            count
                .is_none()
                .then_some("Keys typed as the link dropped may not have reached the pane.")
        );
    }
}

fn loss(rt: &rune::Runtime<Desk>) -> Option<&str> {
    let toast = rt
        .state
        .toasts()
        .entries()
        .iter()
        .find(|t| t.options.text.starts_with("Keys typed as the link dropped"))?;
    assert_eq!(toast.options.kind, crate::desk::NoticeKind::Error);
    Some(&toast.options.text)
}

#[test]
fn a_confirmed_missing_key_after_the_resend_window_is_reported_not_replayed() {
    let (client, mut rt) = drop_after_ab();
    client.with_control(|control| {
        control.observe_time(control.observed_time() + std::time::Duration::from_secs(31));
    });
    resume(&client, &mut rt, counted(1, 8, Some(1)));
    assert_no_typing(&client);
    assert_eq!(
        loss(&rt),
        Some("Keys typed as the link dropped didn't reach the pane.")
    );
    assert_eq!(rt.state.input_refusals, 0);
}
