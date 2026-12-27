//! A reconnect to the same server, through the window's own poll and the
//! connection it really makes: an inventory first, then the session's
//! terminals one by one. The terminal must stay on screen throughout.

use std::sync::Arc;

use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery, Status};
use phux_client_runtime::{Client, Runtime};
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};

use crate::desk::{Desk, input};
use crate::launch::Resolved;
use crate::test_support::drive::poll_at;
use crate::test_support::{assert_no_typing, sent_without_typing};

mod first_size;
mod motion;
mod returning;
mod shutdown;
mod tab;
mod typing;

pub(super) fn terminal() -> ResourceId {
    ResourceId::local(1)
}

use crate::wire_fixture::{answer, attached, bootstrap, outbound as sent};

pub(super) fn snapshot() -> SessionSnapshot {
    let (session, window) = (SessionId::new(1), WindowId::new(1));
    let shell = WindowInfo::new(window, session, "shell").with_active_resource(Some(terminal()));
    SessionSnapshot::new(session, window, terminal())
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![shell])
        .with_resources(vec![
            ResourceInfo::new(terminal(), window, 80, 24).with_session(Some(session)),
        ])
}

/// The server answers a new connection: the same incarnation, and an
/// inventory of one session holding one terminal.
fn greet(client: &Client) {
    greet_as(client, 1);
}

/// [`greet`] from server incarnation `server`.
fn greet_as(client: &Client, server: u8) {
    assert_no_typing(client);
    inventory(client, crate::wire_fixture::hello(server, false));
}

std::thread_local! {
    /// A session ATTACH the client sent straight after `HELLO_OK`, for
    /// [`stream`] to answer.
    pub(super) static HELD_ATTACH: std::cell::Cell<Option<u32>> = const { std::cell::Cell::new(None) };
}

/// The server's answer to a new connection's first requests: the
/// inventory, or (back on the same incarnation with a session attached) the
/// session's ATTACH, whose snapshot is the inventory. [`stream`] answers
/// that ATTACH.
fn inventory(client: &Client, hello: FrameKind) {
    client.feed(hello).expect("hello");
    let read = |frame: &FrameKind| match frame {
        FrameKind::Command {
            request_id,
            command: Command::GetState { .. },
        } => Some(*request_id),
        _ => None,
    };
    let frames = sent_without_typing(client);
    if let Some(request_id) = frames.iter().find_map(read) {
        answer(client, request_id, CommandValue::State(snapshot()));
        return;
    }
    let attach_id = crate::wire_fixture::attach_id(&frames).expect("an inventory or an attach");
    HELD_ATTACH.with(|held| held.set(Some(attach_id)));
}

/// The server streams the terminal the window subscribed to, showing `says`.
fn stream(client: &Client, round: u64, says: &str) {
    let frames = sent_without_typing(client);
    let held = HELD_ATTACH.with(std::cell::Cell::take);
    if let Some(attach_id) = held.or_else(|| crate::wire_fixture::attach_id(&frames)) {
        attached(client, attach_id, snapshot());
        bootstrap(client, &terminal(), [round; 2], [80, 24], says.as_bytes());
        client
            .feed(FrameKind::AttachReady { attach_id })
            .expect("attach ready");
        return;
    }
    let subscribe = |frame: &FrameKind| match frame {
        FrameKind::Command {
            request_id,
            command: Command::AttachResource { terminal_id, .. },
        } if *terminal_id == terminal() => Some(*request_id),
        _ => None,
    };
    let request_id = frames
        .iter()
        .find_map(subscribe)
        .expect("the window subscribes to its terminal");
    client
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::Ok,
        })
        .expect("the subscription");
    bootstrap(client, &terminal(), [round; 2], [80, 24], says.as_bytes());
}

/// The first row of the terminal on screen, or `None` with nothing painted.
fn on_screen(rt: &rune::Runtime<Desk>, client: &Client) -> Option<String> {
    let view = rt.state.connection.shown.as_ref()?.view?;
    let frame = client.acquire_view(view)?;
    rt.state.connection.layout.as_ref()?;
    if rt.find("placeholder-machines").is_some() {
        return None;
    }
    let cells = 0..usize::from(frame.cols);
    let row: String = cells
        .map(|cell| String::from_utf8_lossy(frame.buffer.cell_text(cell)).into_owned())
        .collect();
    Some(row.trim_end().to_owned())
}

fn type_x(rt: &mut rune::Runtime<Desk>) {
    rt.update(|desk, _| {
        let _ = desk.send_input(None, None, |control, id| control.send_text(id, "x"));
    });
}

#[test]
fn a_reconnect_to_the_same_server_never_takes_the_terminal_off_screen() {
    reconnects_in_place(false, (1100.0, 720.0));
    reconnects_in_place(true, (393.0, 852.0));
}

#[test]
fn refreshing_an_unresponsive_stream_opens_the_replacement_without_another_choice() {
    let old = Arc::new(Runtime::embedded(ControlOptions::default()));
    let mut desk = Desk::with_preferences(
        &Resolved::embedded(None),
        None,
        rune::prefs::Prefs::memory(),
    );
    desk.link.heard = true;
    desk.connection.client = Some(old.clone());
    let mut rt = crate::test_support::app(desk, (1100.0, 720.0), 1.0);
    old.with_control(ControlPlane::connection_opened);
    greet(&old);
    poll_at(&mut rt, 1.0);
    rt.update(|desk, tx| {
        desk.poll(12.0, tx);
    });
    rt.frame(0.02);
    assert!(rt.find("placeholder-refresh").is_some());
    // Embedded launch does not run the installed CLI or dial a real server.
    assert!(rt.accessibility_action("placeholder-refresh", rune::a11y::Action::Click, None));
    rt.frame(0.02);
    assert!(rt.state.connection.client.is_none());
    assert!(rt.state.connection.view_intents.is_empty());
    let replacement = Arc::new(Runtime::embedded(ControlOptions::default()));
    rt.state.connection.client = Some(replacement.clone());
    replacement.with_control(ControlPlane::connection_opened);
    greet(&replacement);
    poll_at(&mut rt, 1.0);
    stream(&replacement, 2, "recovered");
    poll_at(&mut rt, 1.0);
    assert_eq!(on_screen(&rt, &replacement).as_deref(), Some("recovered"));
}

fn reconnects_in_place(phone: bool, size: (f32, f32)) {
    // The options `sessions::connect` dials with, as far as they matter here.
    let client = Arc::new(Runtime::embedded(ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }));
    let mut desk = crate::test_support::window().with_phone(phone);
    desk.link.heard = true; // no first-run tour over the terminal
    desk.connection.client = Some(Arc::clone(&client));
    let env = rune::Env::new(true, 2.0);
    let mut rt = crate::test_support::runtime(desk, crate::ui::view, size, env);

    client.with_control(ControlPlane::connection_opened);
    greet(&client);
    poll_at(&mut rt, 1.0);
    assert_eq!(on_screen(&rt, &client), None, "nothing is streamed yet");
    assert!(rt.find("placeholder-refresh").is_none());
    poll_at(&mut rt, 12.0);
    assert!(
        rt.find("placeholder-refresh").is_some(),
        "a silent stream offers recovery"
    );
    stream(&client, 1, "one");
    poll_at(&mut rt, 1.0);
    assert_eq!(on_screen(&rt, &client).as_deref(), Some("one"));
    assert!(
        rt.find("placeholder-refresh").is_none(),
        "late first frame recovers in place"
    );

    // The socket drops. The screen stays, and input waits for the link
    // (`typing` follows it there) instead of going out on the dead one.
    client.with_control(|control| control.connection_lost(None));
    poll_at(&mut rt, 1.0);
    assert_eq!(rt.state.connection.status, Status::Connecting);
    assert_eq!(on_screen(&rt, &client).as_deref(), Some("one"));
    type_x(&mut rt);
    let notice = rt.state.notice.as_ref().map(|notice| notice.text.as_str());
    assert_ne!(notice, Some(input::INPUT_PAUSED));
    assert_no_typing(&client);

    // A new connection: its epoch reopens the view in the same poll, on the
    // replica the runtime kept, so no frame is drawn without the terminal.
    client.with_control(ControlPlane::connection_opened);
    poll_at(&mut rt, 1.0);
    assert_eq!(on_screen(&rt, &client).as_deref(), Some("one"));
    greet(&client);
    poll_at(&mut rt, 1.0);
    assert_eq!(on_screen(&rt, &client).as_deref(), Some("one"));

    // The same incarnation re-attached the session straight after HELLO_OK;
    // its stream resumes into what is on screen, and typing reaches it.
    stream(&client, 2, "\x1b[2J\x1b[Htwo");
    poll_at(&mut rt, 1.0);
    assert_eq!(rt.state.connection.status, Status::Attached);
    assert_eq!(on_screen(&rt, &client).as_deref(), Some("two"));
    assert_no_typing(&client);
    type_x(&mut rt);
    // The first key can also flush a pending fit for this pane.
    let mut frames = sent(&client);
    frames.retain(|frame| !matches!(frame, FrameKind::ResizeTerminal { terminal_id, .. } if *terminal_id == terminal()));
    let [FrameKind::InputKey { terminal_id, event }] = frames.as_slice() else {
        panic!("expected one key after recovery, got {frames:?}");
    };
    assert_eq!(*terminal_id, terminal());
    assert_eq!(event.text.as_deref(), Some("x"));
}

/// A server restart: the new incarnation restored the session, and its
/// terminal answers to the same id. The pane comes back by itself.
#[test]
fn a_restarted_server_streams_the_pane_again_without_a_tap() {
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
    assert_eq!(on_screen(&rt, &client).as_deref(), Some("before"));

    client.with_control(|control| control.connection_lost(None));
    poll_at(&mut rt, 1.0);
    client.with_control(ControlPlane::connection_opened);
    greet_as(&client, 2);
    poll_at(&mut rt, 1.0);
    stream(&client, 2, "\x1b[2J\x1b[Hafter");
    poll_at(&mut rt, 1.0);
    assert_eq!(on_screen(&rt, &client).as_deref(), Some("after"));
    poll_at(&mut rt, 12.0);
    assert!(
        rt.find("placeholder-refresh").is_none(),
        "no Try again: {:?}",
        rt.state.notice.as_ref().map(|n| &n.text)
    );
}
