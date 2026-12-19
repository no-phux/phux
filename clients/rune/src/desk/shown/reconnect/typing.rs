//! Keys typed while the link dials back, as a phone app's does on coming
//! back from the background: they wait for it, rather than the first one
//! being lost ("echo" arriving as "cho"), and go only to the same server.

use super::*;
use crate::keys::Typed;

/// The text each key sent since the last read carries, in order.
fn keys(client: &Client) -> String {
    (sent(client).into_iter())
        .filter_map(|frame| match frame {
            FrameKind::InputKey { event, .. } => event.text,
            _ => None,
        })
        .collect()
}

fn type_text(rt: &mut rune::Runtime<Desk>, text: &str) {
    rt.update(|desk, _| desk.send_typed(&Typed::Text(text.to_owned())));
}

/// A phone showing the pane, whose link drops, takes "e" while it dials
/// back to server incarnation `server`, then "cho" once the pane streams
/// again. What the server got, and how often input was refused.
fn echo_across_a_redial(server: u8, poll_during_dial: bool) -> (String, u64) {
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
    greet(&client);
    poll_at(&mut rt, 1.0);
    stream(&client, 1, "before");
    poll_at(&mut rt, 1.1);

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
