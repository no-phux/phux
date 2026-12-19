//! A restarting server ends its panes before it drops the connection: a
//! `systemctl restart` stops them all at once. The phone may see its
//! session gone for a moment before the socket closes, and the session is
//! back once the server restored it. That is no session ending.

use super::*;
use phux_protocol::wire::frame::CloseReason;

/// The old server, stopping: the shown pane ended and the roster that
/// follows no longer lists its session.
fn stopping(client: &Client) -> Result<(), String> {
    client
        .feed(FrameKind::ResourceClosed {
            terminal_id: terminal(),
            exit_status: None,
            reason: CloseReason::Exited,
            signal: Some(15),
        })
        .map_err(|e| format!("the pane's end: {e:?}"))?;
    let (session, window, other) = (SessionId::new(2), WindowId::new(2), ResourceId::local(2));
    let snapshot = SessionSnapshot::new(session, window, other.clone())
        .with_sessions(vec![SessionInfo::new(session, "other")])
        .with_windows(vec![WindowInfo::new(window, session, "shell")])
        .with_resources(vec![
            ResourceInfo::new(other, window, 80, 24).with_session(Some(session)),
        ]);
    let request_id = client
        .with_control(ControlPlane::refresh_topology)
        .ok_or("no topology read")?;
    client
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::State(snapshot)),
        })
        .map_err(|e| format!("the roster: {e:?}"))
}

#[test]
fn a_server_restart_never_lands_the_phone_on_sessions() -> Result<(), String> {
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
    poll_at(&mut rt, 1.0);
    if on_screen(&rt, &client).as_deref() != Some("before") {
        return Err("the pane first".into());
    }
    poll_at(&mut rt, 1.5);

    // The pane ends and the roster drops its session, a few frames before
    // the connection does.
    stopping(&client)?;
    for at in [2.0, 2.016, 2.033] {
        poll_at(&mut rt, at);
    }
    client.with_control(|control| control.connection_lost(None));
    poll_at(&mut rt, 3.0);
    client.with_control(ControlPlane::connection_opened);
    greet_as(&client, 2);
    poll_at(&mut rt, 4.0);
    stream(&client, 2, "\x1b[2J\x1b[Hafter");
    for at in 5..20 {
        poll_at(&mut rt, f64::from(at));
    }
    let said: Vec<_> = (rt.state.toasts().entries().iter())
        .map(|t| t.options.text.clone())
        .collect();
    if rt.find("phone-session-list").is_some() || said.iter().any(|t| t.contains("ended")) {
        return Err(format!("parked on Sessions; said {said:?}"));
    }
    match on_screen(&rt, &client) {
        Some(row) if row == "after" => Ok(()),
        other => Err(format!("the restored pane, live: {other:?}")),
    }
}
