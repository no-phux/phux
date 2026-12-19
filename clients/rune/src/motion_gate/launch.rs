//! The window before and between its pictures, through its own poll and a
//! server it really talks to (`wire_fixture`): a launch whose server
//! answers within a few frames shows nothing but the ground, then its
//! picture fading in; a slow one says so only once it is worth saying, and
//! more as it lasts; a retry and a host switch hold the last picture,
//! dimmed, until the new connection's own lands. No frame is blank. The
//! window opens hidden and comes on screen only with more than its ground.

use std::sync::Arc;
use std::time::{Duration, Instant};

use phux_client_runtime::control::{ControlOptions, ControlPlane, SessionRecovery};
use phux_client_runtime::{Client, Runtime};
use phux_protocol::ids::{ResourceId, SessionId, WindowId};
use phux_protocol::wire::frame::{Command, CommandResult, CommandValue, FrameKind};
use phux_protocol::wire::info::{ResourceInfo, SessionInfo, SessionSnapshot, WindowInfo};
use rune::Env;
use rune::motion_gate::{AllowRow, Job, Recording, Run};

use super::{HZ, SIZE, Stage, cell, film, times};
use crate::desk::Desk;
use crate::launch::Resolved;
use crate::test_support::{SCALE, live, scene::SCREEN};
use crate::wire_fixture::{answer, bootstrap, hello, outbound, request};

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("launch/cold-fast", cold_fast),
        cell("launch/cold-slow", cold_slow),
        cell("link/retry", retry),
        cell("link/retry-fails", retry_fails),
        cell("machines/switch", switch),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    const CELLS: &str = "launch/|link/retry|machines/switch";
    vec![
        AllowRow::new(
            "",
            "sidebar-",
            CELLS,
            "the sessions list follows the server's inventory, which a \
             connection's poll lands in one frame; its rows' arrival is \
             the sidebar's to animate, not the stage's",
        ),
        AllowRow::new(
            "",
            "titlebar-",
            CELLS,
            "the tab strip follows the same inventory as the sidebar",
        ),
        AllowRow::new(
            "",
            "machine-switch",
            "machines/switch",
            "the host picker's name changes as the switch is made, a \
             person's choice in the Hosts menu this cell skips",
        ),
        AllowRow::new(
            "pop-in",
            "terminal/stage-",
            "launch/cold-fast|link/retry|machines/switch",
            "a window's first picture after a wait that said nothing lands \
             whole, its rows with it (each cell's launch): nothing about it \
             was said, so nothing fades",
        ),
        AllowRow::new(
            "pop-in",
            "terminal/stage-wait",
            "launch/cold-slow",
            "the window opens hidden and comes on screen with its wait: \
             the wait is there as the window appears, nothing to fade over",
        ),
        AllowRow::new(
            "pop-in",
            "toast-region",
            "machines/switch",
            "the toast region's own entrance, unchanged by the stage",
        ),
    ]
}

/// The terminal every fixture server lists.
fn terminal() -> ResourceId {
    ResourceId::local(1)
}

/// What the grid's own element is keyed.
const GRID: &str = "grid-@1";

/// An embedded client as `sessions::connect` dials one, as far as it
/// matters here, whose transport has opened.
fn dialed() -> Arc<Client> {
    let client = Arc::new(Runtime::embedded(ControlOptions {
        session_recovery: SessionRecovery::CallerValidated,
        ..ControlOptions::default()
    }));
    client.with_control(ControlPlane::connection_opened);
    client
}

/// A window just launched on `client`, before its server has said a word.
/// Embedded, so nothing here starts or dials a real server.
fn launched(client: &Arc<Client>) -> Stage {
    let mut prefs = rune::prefs::Prefs::memory();
    prefs.set("theme", &String::new()).expect("a theme");
    let mut desk = Desk::with_preferences(&Resolved::embedded(None), None, prefs);
    desk.settings.motion = super::style();
    // No first-run tour over the terminal.
    desk.heard_before();
    desk.attach_undialed(Arc::clone(client));
    // As `lib.rs` opens the main window.
    desk.link.stage.hidden = true;
    // Every live frame, including Stage::act, advances Desk::set_clock.
    // Start far behind real time so a leaked elapsed()/now() is not a
    // load-dependent race: the link must follow the recording's clock.
    desk.link.use_clock(
        Instant::now()
            .checked_sub(Duration::from_secs(3600))
            .unwrap(),
    );
    let rt = live::live(desk, SIZE, Env::new(true, SCALE));
    let mut run = Run::new(rt, HZ);
    let film = film::Film::start(&mut run);
    let meter = film.is_none().then(|| times::Meter::start(&mut run));
    Stage { run, film, meter }
}

fn snapshot() -> SessionSnapshot {
    let (session, window) = (SessionId::new(1), WindowId::new(1));
    let shell = WindowInfo::new(window, session, "shell").with_active_resource(Some(terminal()));
    SessionSnapshot::new(session, window, terminal())
        .with_sessions(vec![SessionInfo::new(session, "work")])
        .with_windows(vec![shell])
        .with_resources(vec![ResourceInfo::new(terminal(), window, 120, 40)])
}

/// The server answers: server `server`'s hello, then an inventory of one
/// session holding the one terminal.
fn greet(client: &Client, server: u8) {
    let _ = client.take_outbound();
    client.feed(hello(server, false)).expect("hello");
    let inventory = request(&outbound(client), |c| matches!(c, Command::GetState { .. }));
    answer(
        client,
        inventory.expect("an inventory"),
        CommandValue::State(snapshot()),
    );
}

/// The server streams the terminal the window subscribed to, `says` on it.
fn stream(client: &Client, round: u64, says: &str) {
    let frames = outbound(client);
    if let Some(attach_id) = crate::wire_fixture::attach_id(&frames) {
        crate::wire_fixture::attached(client, attach_id, snapshot());
        bootstrap(client, &terminal(), [round; 2], [120, 40], says.as_bytes());
        client
            .feed(FrameKind::AttachReady { attach_id })
            .expect("attach ready");
        return;
    }
    let subscribed = frames.into_iter().find_map(|frame| match frame {
        FrameKind::Command {
            request_id,
            command: Command::AttachResource { terminal_id, .. },
        } if terminal_id == terminal() => Some(request_id),
        _ => None,
    });
    let request_id = subscribed.expect("the window subscribes to its terminal");
    client
        .feed(FrameKind::CommandResult {
            request_id,
            result: CommandResult::Ok,
        })
        .expect("the subscription");
    bootstrap(client, &terminal(), [round; 2], [120, 40], says.as_bytes());
}

/// `secs` of frames, each polled as the window polls, `check` after each.
fn polled(s: &mut Stage, secs: f64, check: &mut impl FnMut(&rune::Runtime<Desk>)) {
    for _ in 0..crate::num::sat_usize((secs / s.run.dt).round()) {
        s.run.rt.update(|d, tx| {
            // Actions and full polls run at the last recorded frame's time;
            // step's live poll advances both clocks before presenting next.
            let clock = d.app_clock();
            d.poll(clock, tx);
        });
        s.step();
        check(&s.run.rt);
    }
}

/// The wait the window says it is in, never seen on a fast path.
fn never_waits(rt: &rune::Runtime<Desk>) {
    assert!(rt.presented("placeholder").is_none(), "a wait flashed");
}

/// The window stays hidden while only its ground would show, and comes on
/// screen with its picture or its wait drawn whole.
fn shown_with_more_than_ground(rt: &rune::Runtime<Desk>, was_hidden: &mut bool) {
    let more = rt.presented(GRID).or_else(|| rt.presented("placeholder"));
    let hidden = rt.state.link.stage.hidden;
    assert_eq!(hidden, more.is_none(), "hidden while only the ground shows");
    if std::mem::replace(was_hidden, hidden)
        && let Some((_, opacity)) = more
    {
        assert!((opacity - 1.0).abs() < 1e-3, "it comes on whole: {opacity}");
    }
}

/// No frame without the terminal on it.
fn never_blank(rt: &rune::Runtime<Desk>) {
    never_waits(rt);
    assert!(rt.presented(GRID).is_some(), "a frame with no terminal");
}

/// Its server answers within a few frames: the ground, then the whole
/// picture at once, its sidebar rows with it, and no word about waiting.
fn cold_fast() -> Recording {
    let client = dialed();
    let mut s = launched(&client);
    let mut hidden = true;
    let mut check = |rt: &rune::Runtime<Desk>| {
        first_frame_whole(rt);
        shown_with_more_than_ground(rt, &mut hidden);
    };
    polled(&mut s, 2.0 / HZ, &mut check);
    greet(&client, 1);
    polled(&mut s, 2.0 / HZ, &mut check);
    stream(&client, 1, SCREEN);
    polled(&mut s, 1.0, &mut check);
    assert!(!hidden, "the picture shows the window");
    let (_, opacity) = s.run.rt.presented(GRID).expect("the terminal");
    assert!((opacity - 1.0).abs() < 1e-3, "the picture lands whole");
    s.done()
}

/// No wait, and the terminal and its row arrive in one frame, the
/// terminal drawn whole: no rows before the picture, no picture fading in.
fn first_frame_whole(rt: &rune::Runtime<Desk>) {
    never_waits(rt);
    let row = crate::ui::element_keys::sidebar_row(&terminal());
    let grid = rt.presented(GRID);
    assert_eq!(
        rt.presented(&row).is_some(),
        grid.is_some(),
        "rows land with the picture"
    );
    if let Some((_, opacity)) = grid {
        assert!(
            (opacity - 1.0).abs() < 1e-3,
            "the first picture lands whole: {opacity}"
        );
    }
}

/// A slow server: the ground for the first moment, then what the window is
/// doing, then that it is taking longer than usual, its title still where
/// it was; then the picture fades in as the wait fades out.
fn cold_slow() -> Recording {
    let client = dialed();
    let mut s = launched(&client);
    let mut hidden = true;
    polled(&mut s, 0.2, &mut |rt| {
        never_waits(rt);
        shown_with_more_than_ground(rt, &mut hidden);
    });
    polled(&mut s, 0.4, &mut |rt| {
        shown_with_more_than_ground(rt, &mut hidden);
    });
    assert!(!hidden, "the wait shows the window");
    let title = |rt: &rune::Runtime<Desk>| rt.presented("placeholder-title").map(|(r, _)| r);
    let said = title(&s.run.rt).expect("the wait shows once due");
    greet(&client, 1);
    polled(&mut s, 2.6, &mut |rt| {
        assert_eq!(title(rt), Some(said), "the wait never moves");
    });
    assert!(
        s.run.rt.presented("placeholder-detail").is_some(),
        "a slow wait says so"
    );
    assert_eq!(title(&s.run.rt), Some(said), "saying more moves nothing");
    stream(&client, 1, SCREEN);
    polled(&mut s, 1.0, &mut |_| {});
    assert!(s.run.rt.presented("placeholder").is_none(), "the wait went");
    s.done()
}

/// A window on its terminal, connected through `client`.
fn connected(client: &Arc<Client>) -> Stage {
    let mut s = launched(client);
    greet(client, 1);
    polled(&mut s, 2.0 / HZ, &mut |_| {});
    stream(client, 1, SCREEN);
    polled(&mut s, 1.5, &mut |_| {});
    s
}

/// Retry on a connection that ended: a new client, the same server. The
/// terminal stays on screen, dimmed under the banner, until the new
/// connection's own frame of it lands.
fn retry() -> Recording {
    let old = dialed();
    let mut s = connected(&old);
    s.act("the connection drops", |rt| {
        old.with_control(|control| control.connection_lost(None));
        rt.update(|d, _| d.link.down_for(std::time::Duration::from_secs(2)));
    });
    polled(&mut s, 0.5, &mut never_blank);
    assert!(
        s.run.rt.presented("reconnect-feedback").is_some(),
        "it says so"
    );
    let new = dialed();
    s.act("Retry", |rt| {
        rt.update(|d, _| d.retry_undialed(Arc::clone(&new)));
    });
    polled(&mut s, 0.3, &mut never_blank);
    greet(&new, 1);
    polled(&mut s, 0.1, &mut never_blank);
    stream(&new, 2, SCREEN);
    polled(&mut s, 1.0, &mut never_blank);
    s.done()
}

/// Retry onto a server that is still down: the new dial fails, and the
/// terminal stays on screen, dimmed under the one banner that says so,
/// with no dead end drawn under it.
fn retry_fails() -> Recording {
    let old = dialed();
    let mut s = connected(&old);
    s.act("the connection drops", |rt| {
        old.with_control(|control| control.connection_lost(None));
        rt.update(|d, _| d.link.down_for(std::time::Duration::from_secs(2)));
    });
    polled(&mut s, 0.5, &mut never_blank);
    let new = dialed();
    s.act("Retry", |rt| {
        rt.update(|d, _| d.retry_undialed(Arc::clone(&new)));
    });
    polled(&mut s, 0.3, &mut never_blank);
    s.act("the server is still down", |rt| {
        new.with_control(|control| control.fail("connect: no answer within the initial budget"));
        // The replacement has failed during the same, already visible outage.
        rt.update(|d, _| d.link.down_for(Duration::from_secs(2)));
    });
    polled(&mut s, 1.5, &mut |rt| {
        never_blank(rt);
        let d = &rt.state;
        assert!(Arc::ptr_eq(d.connection.client.as_ref().unwrap(), &new));
        assert_eq!(new.status(), phux_client_runtime::control::Status::Failed);
        assert!(d.link.stage.held.is_some(), "the picture stays through it");
        assert!(
            rt.presented("reconnect-feedback").is_some(),
            "the banner says so"
        );
    });
    s.done()
}

/// A move to another host: the last host's picture stays, dimmed and
/// saying where the window is going, through the new host's answer and
/// layout, until its own picture is drawn; then that one takes its place
/// as the dimming lifts. No frame is blank or says it is waiting.
fn switch() -> Recording {
    let old = dialed();
    let mut s = connected(&old);
    let new = dialed();
    s.act("switch to devbox", |rt| {
        rt.update(|d, _| d.switch_undialed("devbox", Arc::clone(&new)));
    });
    polled(&mut s, 0.6, &mut never_blank);
    let said = s.run.rt.accessibility_json().to_string();
    assert!(
        said.contains("Switching to devbox"),
        "it says where it goes"
    );
    greet(&new, 2);
    polled(&mut s, 0.4, &mut never_blank);
    let d = &s.run.rt.state;
    assert!(d.link.stage.held.is_some(), "held until its own picture");
    stream(&new, 1, "\x1b[2J\x1b[Hdevbox$ ");
    polled(&mut s, 1.0, &mut never_blank);
    let d = &s.run.rt.state;
    assert!(
        d.link.stage.held.is_none(),
        "its own picture took its place"
    );
    let (_, opacity) = s.run.rt.presented(GRID).expect("the new host's terminal");
    assert!((opacity - 1.0).abs() < 1e-3, "the dimming lifted");
    assert!(
        s.run.rt.presented("reconnect-feedback").is_none(),
        "the banner went"
    );
    s.done()
}
