//! The switcher's order follows every way the window changes session, not
//! only the ones that pass through the palette.

use std::sync::Arc;

use phux_client_runtime::Client;
use phux_client_runtime::control::{ControlOptions, Status, Topology};
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{AttachTarget, Command, CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{SessionInfo, SessionSnapshot};
use rune::Runtime;

use crate::desk::Desk;
use crate::palette::{Mode, Target};

/// A greeted connection to a server with sessions `a`, `b` and `c`. No
/// process or socket.
fn three_sessions() -> (Arc<Client>, Desk) {
    let (client, asked) =
        crate::wire_fixture::greeted(ControlOptions::default(), crate::wire_fixture::caps(&[]));
    let snapshot = SessionSnapshot::new(SessionId::new(1), WindowId::new(1), ResourceId::local(0))
        .with_sessions(
            (["a", "b", "c"].into_iter().zip(1..))
                .map(|(name, id)| SessionInfo::new(SessionId::new(id), name))
                .collect(),
        );
    for frame in asked {
        if let FrameKind::Command {
            request_id,
            command: Command::GetState { .. },
        } = frame
        {
            let result = CommandResult::OkWith(CommandValue::State(snapshot.clone()));
            client
                .feed(FrameKind::CommandResult { request_id, result })
                .unwrap();
        }
    }
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(client.clone());
    desk.connection.status = Status::Attached;
    desk.connection.topology = Some(Topology::from_snapshot(&snapshot));
    desk.connection.seed_view_sources(&[1; 16], &[]);
    (client, desk)
}

/// The window over `desk`.
fn window(desk: Desk) -> Runtime<Desk> {
    use crate::test_support::{SCALE, SIZE};
    crate::test_support::app(desk, SIZE, SCALE)
}

/// Move the window to `name` as a sidebar click or a chord would, then
/// poll, as the runtime does after every change.
fn switch(client: &Client, rt: &mut Runtime<Desk>, name: &str) {
    client.attach_session(AttachTarget::ByName(name.into()));
    assert_eq!(rt.state.selected_session_name().as_deref(), Some(name));
    rt.update(|d, tx| {
        d.poll(1.0, tx);
    });
}

fn switcher(rt: &mut Runtime<Desk>) -> Vec<Target> {
    rt.update(|d, _| d.open_palette(Mode::Sessions));
    let hits = rt.state.palette_hits();
    hits.into_iter().map(|hit| hit.item.target).collect()
}

fn session(name: &str) -> Target {
    Target::Session(name.to_owned())
}

/// Opened once in `a`, then moved to `b` and `c` by other means: the
/// switcher leads with `b`, the session just left, so Return goes back.
#[test]
fn the_switcher_leads_with_the_session_left_however_it_was_left() {
    let (client, desk) = three_sessions();
    let mut rt = window(desk);
    switch(&client, &mut rt, "a");
    let _ = switcher(&mut rt);
    rt.update(|d, _| d.close_palette());
    switch(&client, &mut rt, "b");
    switch(&client, &mut rt, "c");
    assert_eq!(
        switcher(&mut rt),
        [session("b"), session("a"), session("c")]
    );
}

/// Visits on one machine never order another's sessions of the same name.
#[test]
fn another_machine_starts_with_no_visits() {
    let (client, desk) = three_sessions();
    let mut rt = window(desk);
    switch(&client, &mut rt, "b");
    switch(&client, &mut rt, "a");
    rt.update(|d, _| d.connection.seed_view_sources(&[2; 16], &[]));
    assert_eq!(
        switcher(&mut rt),
        [session("b"), session("c"), session("a")],
        "stored order, the current session last"
    );
}

#[test]
fn desktop_suggestions_skip_the_current_missing_and_other_machines_sessions() {
    let (client, desk) = three_sessions();
    let mut rt = window(desk);
    switch(&client, &mut rt, "a");
    switch(&client, &mut rt, "b");
    switch(&client, &mut rt, "c");
    rt.update(|d, _| {
        d.was_in("gone");
        d.toggle_palette();
    });
    let rows = rt.state.palette_rows();
    assert_eq!(rows[0].item.target, session("b"));
    assert_eq!(rows[1].item.target, session("a"));
    assert_eq!(
        rt.state.palette_headings(&rows),
        [(0, "Recent sessions"), (2, "Commands")]
    );
    rt.update(|d, tx| {
        let down = crate::keys::plain(rune::Key::Down);
        d.palette_key(&down, tx);
        d.palette_key(&down, tx);
    });
    let picked = rt.state.palette_target(None);
    assert_eq!(picked, Some(rows[2].item.target.clone()));
    rt.update(|d, _| d.connection.seed_view_sources(&[2; 16], &[]));
    assert_eq!(rt.state.palette_target(None), picked);
    assert_eq!(rt.state.selected_row(&rt.state.palette_rows()), Some(0));
    assert!(
        rt.state
            .palette_rows()
            .iter()
            .all(|row| !matches!(row.item.target, Target::Session(_)))
    );
}
