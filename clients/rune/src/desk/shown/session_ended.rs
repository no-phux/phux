//! The phone's session ending under it, killed from another client: it
//! lands on Sessions and says so, rather than quietly opening a pane of
//! some other session.
use super::*;
use crate::test_support::{
    self,
    drive::poll_at,
    terminal::{Replica, organized},
};
use crate::wire_fixture::outbound;
use phux_client_runtime::control::ControlPlane;
use phux_protocol::caps::ServerCapabilities;
use phux_protocol::ids::{SessionId, WindowId};
use phux_protocol::wire::frame::{CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot};

fn id(n: u32) -> ResourceId {
    ResourceId::local(n)
}

/// The server after `budget` was killed: only `s2` and its pane remain.
fn without_budget(client: &Client) -> Result<(), String> {
    client
        .feed(FrameKind::ResourceClosed {
            terminal_id: id(1),
            exit_status: None,
            reason: phux_protocol::wire::frame::CloseReason::Unknown,
            signal: None,
        })
        .map_err(|e| format!("{e:?}"))?;
    let snapshot = SessionSnapshot::new(SessionId::new(2), WindowId::new(2), id(2))
        .with_sessions(vec![SessionInfo::new(SessionId::new(2), "s2")])
        .with_resources(vec![
            ResourceInfo::new(id(2), WindowId::new(2), 80, 24)
                .with_session(Some(SessionId::new(2))),
        ]);
    let request_id = client
        .with_control(ControlPlane::refresh_topology)
        .ok_or("no topology read")?;
    client
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::OkWith(CommandValue::State(snapshot)),
        })
        .map_err(|e| format!("{e:?}"))
}

#[test]
fn the_phone_lands_on_sessions_when_its_session_is_killed() -> Result<(), String> {
    let replica = Replica::spread(80, 24, 2, 2, organized(ServerCapabilities::new()));
    let mut desk = replica.window().with_phone(true);
    desk.show(&id(1), "budget");
    outbound(&replica.client);
    let mut rt = test_support::app(desk, (393.0, 852.0), 1.0);
    poll_at(&mut rt, 1.0);
    if rt.state.shown_resource() != Some(&id(1)) {
        return Err(format!(
            "budget's pane first: {:?}",
            rt.state.shown_resource()
        ));
    }
    without_budget(&replica.client)?;
    for at in 2..6 {
        poll_at(&mut rt, f64::from(at));
    }
    let page = rt.state.phone_page();
    let shown = rt.state.shown_resource().cloned();
    let said: Vec<_> = rt
        .state
        .toasts()
        .entries()
        .iter()
        .map(|t| t.options.text.clone())
        .collect();
    if rt.find("phone-session-list").is_none() {
        return Err(format!("on Sessions, not {page:?} showing {shown:?}"));
    }
    if !said.iter().any(|text| text.contains("budget")) {
        return Err(format!("a note names the session: {said:?}"));
    }
    // Nothing claims to be opening under the sheet, however long it stays.
    for at in 6..20 {
        poll_at(&mut rt, f64::from(at));
    }
    for under in ["placeholder-refresh", "stage-wait", "pane-opening"] {
        if rt.find(under).is_some() {
            return Err(format!("{under} under Sessions: {:?}", rt.state.standing()));
        }
    }
    // Picked from Sessions, a pane opens as ever.
    rt.update(|d, _| d.show(&id(2), "s2"));
    for at in 20..23 {
        poll_at(&mut rt, f64::from(at));
    }
    if rt.state.shown_resource() != Some(&id(2)) {
        return Err(format!("s2 once picked: {:?}", rt.state.shown_resource()));
    }
    Ok(())
}
