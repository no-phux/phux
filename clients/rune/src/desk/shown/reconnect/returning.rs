//! After a reconnect, a pane seen before comes back with its last screen,
//! not a blank "Opening…", until its own stream lands (phux-4hqmt.4).

use std::sync::Arc;

use phux_client_runtime::Runtime;
use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery};
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

use super::{attached, bootstrap, sent_without_typing};
use crate::desk::Desk;
use crate::test_support::drive::poll_at;
use crate::wire_fixture::answer;

fn one() -> ResourceId {
    ResourceId::local(1)
}

fn two() -> ResourceId {
    ResourceId::local(2)
}

fn inventory() -> SessionSnapshot {
    inventory_at(&one())
}

/// The inventory, attached to the session holding `at`.
fn inventory_at(at: &ResourceId) -> SessionSnapshot {
    let (work, other) = (SessionId::new(1), SessionId::new(2));
    let (w1, w2) = (WindowId::new(1), WindowId::new(2));
    let (session, active) = if *at == two() {
        (other, w2)
    } else {
        (work, w1)
    };
    let window = |id, session, active| {
        WindowInfo::new(id, session, "shell").with_active_resource(Some(active))
    };
    let terminal = |id: ResourceId, window, session| {
        ResourceInfo::new(id, window, 80, 24).with_session(Some(session))
    };
    SessionSnapshot::new(session, active, at.clone())
        .with_sessions(vec![
            SessionInfo::new(work, "work"),
            SessionInfo::new(other, "other"),
        ])
        .with_windows(vec![window(w1, work, one()), window(w2, other, two())])
        .with_resources(vec![terminal(one(), w1, work), terminal(two(), w2, other)])
}

fn greet(client: &phux_client_runtime::Client) {
    greet_as(client, 1);
}

/// [`greet`] from server incarnation `server`.
fn greet_as(client: &phux_client_runtime::Client, server: u8) {
    client
        .feed(crate::wire_fixture::hello(server, false))
        .expect("hello");
    let sent = sent_without_typing(client);
    let Some(request_id) = sent.iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::GetState { .. },
        } => Some(*request_id),
        _ => None,
    }) else {
        // The same incarnation re-attached the session: `stream` answers.
        let attach_id = crate::wire_fixture::attach_id(&sent).expect("an inventory or an attach");
        super::HELD_ATTACH.with(|held| held.set(Some(attach_id)));
        return;
    };
    answer(client, request_id, CommandValue::State(inventory()));
}

/// The server streams `terminal`, which the window asked for, showing `says`.
fn stream(client: &phux_client_runtime::Client, terminal: &ResourceId, round: u64, says: &str) {
    let frames = sent_without_typing(client);
    let held = super::HELD_ATTACH.with(std::cell::Cell::take);
    if let Some(attach_id) = held.or_else(|| crate::wire_fixture::attach_id(&frames)) {
        attached(client, attach_id, inventory_at(terminal));
        bootstrap(client, terminal, [round; 2], [80, 24], says.as_bytes());
        client
            .feed(FrameKind::AttachReady { attach_id })
            .expect("attach ready");
        return;
    }
    let request_id = frames
        .iter()
        .find_map(|frame| match frame {
            FrameKind::Command {
                request_id,
                command: Command::AttachResource { terminal_id, .. },
            } if terminal_id == terminal => Some(*request_id),
            _ => None,
        })
        .unwrap_or_else(|| panic!("the window subscribes to {terminal:?}: {frames:?}"));
    client
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::Ok,
        })
        .expect("the subscription");
    bootstrap(client, terminal, [round; 2], [80, 24], says.as_bytes());
}

/// The first row of what the window draws for `id`: its own frame, or the
/// picture standing in for it.
fn drawn(rt: &rune::Runtime<Desk>, id: &ResourceId) -> Option<String> {
    let desk = &rt.state;
    let own = desk
        .connection
        .client
        .as_ref()
        .zip(desk.view_of(id))
        .and_then(|(client, view)| client.acquire_view(view));
    let frame = own.or_else(|| desk.held_frame(id))?;
    let row: String = (0..usize::from(frame.cols))
        .map(|cell| String::from_utf8_lossy(frame.buffer.cell_text(cell)).into_owned())
        .collect();
    Some(row.trim_end().to_owned())
}

/// The options `sessions::connect` dials with, as far as they matter here.
fn options() -> ControlOptions {
    ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }
}

#[test]
fn a_pane_seen_before_a_reconnect_reopens_on_its_last_screen() {
    let (mut rt, client) = replaced_then_reopened(1);
    assert_eq!(drawn(&rt, &one()).as_deref(), Some("one"));
    assert!(
        rt.find("pane-opening").is_none(),
        "no Opening pane… over it"
    );

    // Its own stream then takes over.
    stream(&client, &one(), 3, "\x1b[2J\x1b[Hone again");
    poll_at(&mut rt, 1.0);
    assert_eq!(drawn(&rt, &one()).as_deref(), Some("one again"));
}

/// A restarted server's ids may name other terminals: nothing stands in.
#[test]
fn another_server_incarnation_shows_no_old_screen() {
    let (rt, _client) = replaced_then_reopened(2);
    assert_eq!(drawn(&rt, &one()), None);
}

/// Show pane one, then pane two in another session; replace the ended
/// client with one greeted by incarnation `server`; reopen pane one before
/// its stream lands.
fn replaced_then_reopened(server: u8) -> (rune::Runtime<Desk>, Arc<phux_client_runtime::Client>) {
    let client = Arc::new(Runtime::embedded(options()));
    let mut desk = crate::test_support::window().with_phone(true);
    desk.link.heard = true;
    desk.connection.client = Some(Arc::clone(&client));
    let env = rune::Env::new(true, 2.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (393.0, 852.0), env);

    client.with_control(ControlPlane::connection_opened);
    greet(&client);
    poll_at(&mut rt, 1.0);
    rt.update(|desk, _| desk.show(&one(), "work"));
    poll_at(&mut rt, 1.0);
    stream(&client, &one(), 1, "one");
    poll_at(&mut rt, 1.0);
    assert_eq!(drawn(&rt, &one()).as_deref(), Some("one"));

    // Over to the second pane, which streams too.
    rt.update(|desk, _| desk.show(&two(), "other"));
    poll_at(&mut rt, 1.0);
    stream(&client, &two(), 2, "two");
    poll_at(&mut rt, 1.0);
    assert_eq!(drawn(&rt, &two()).as_deref(), Some("two"));

    // The link stays down past the client's own retries: the window
    // replaces it with a fresh one.
    client.with_control(|control| control.connection_lost(None));
    poll_at(&mut rt, 1.0);
    let client = Arc::new(Runtime::embedded(options()));
    rt.update(|desk, _| desk.retry_undialed(Arc::clone(&client)));
    client.with_control(ControlPlane::connection_opened);
    greet_as(&client, server);
    poll_at(&mut rt, 1.0);

    // Back to the first pane before its stream lands.
    rt.update(|desk, _| desk.show(&one(), "work"));
    poll_at(&mut rt, 1.0);
    (rt, client)
}

/// Back on the phone after a minute away, the same client redials
/// (phux-4hqmt.6): every frame until the new stream lands draws the pane's
/// last screen, and a pane seen before it comes back on its own.
#[test]
fn coming_back_after_a_minute_keeps_the_pane_on_screen_through_the_redial() {
    let client = Arc::new(Runtime::embedded(options()));
    let mut desk = crate::test_support::window().with_phone(true);
    desk.link.heard = true;
    desk.connection.client = Some(Arc::clone(&client));
    let env = rune::Env::new(true, 2.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, (393.0, 852.0), env);
    client.with_control(ControlPlane::connection_opened);
    greet(&client);
    poll_at(&mut rt, 1.0);
    rt.update(|desk, _| desk.show(&one(), "work"));
    poll_at(&mut rt, 1.0);
    stream(&client, &one(), 1, "one");
    poll_at(&mut rt, 1.0);
    rt.update(|desk, _| desk.show(&two(), "other"));
    poll_at(&mut rt, 1.0);
    stream(&client, &two(), 2, "two");
    poll_at(&mut rt, 1.0);

    // A slow link: each step takes seconds of app clock.
    let mut clock = 1.0;
    let mut keeps = |rt: &mut rune::Runtime<Desk>, step: &str| {
        for _ in 0..3 {
            clock += 1.5;
            poll_at(rt, clock);
            assert_eq!(
                drawn(rt, &two()).as_deref(),
                Some("two"),
                "{step} at {clock}"
            );
            for over in ["pane-opening", "placeholder-refresh"] {
                assert!(rt.find(over).is_none(), "{over} {step} at {clock}");
            }
        }
    };
    // The app comes back after 60 s: `resume_link` asks the client to
    // redial, which its driver does as a lost and a new connection.
    rt.update(|desk, _| desk.resume_link(Some(std::time::Duration::from_secs(60))));
    keeps(&mut rt, "on resume");
    client.with_control(|control| control.connection_lost(None));
    keeps(&mut rt, "while the link is down");
    client.with_control(ControlPlane::connection_opened);
    keeps(&mut rt, "while the hello is out");
    greet(&client);
    keeps(&mut rt, "before the stream lands");

    // The new stream takes over.
    stream(&client, &two(), 3, "\x1b[2J\x1b[Htwo again");
    poll_at(&mut rt, clock + 0.1);
    assert_eq!(drawn(&rt, &two()).as_deref(), Some("two again"));

    // The pane seen before the redial comes back on its last screen.
    rt.update(|desk, _| desk.show(&one(), "work"));
    poll_at(&mut rt, clock + 0.2);
    assert_eq!(drawn(&rt, &one()).as_deref(), Some("one"));
    assert!(rt.find("pane-opening").is_none());
}
