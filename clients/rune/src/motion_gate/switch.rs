//! A session switch as a person makes it, against a server that streams
//! another session's pane only once the window asks and answers late: the
//! header, a row, Next Session, the palette, and there and back again.
//! Every frame the server answers ([`Replica::serve`]) and the window runs
//! its own poll, so the gate sees the real select, attach, bootstrap and
//! swap, at 4 frames' latency (a near server), 24 (just long enough for a
//! row's spinner to show) and 48 (0.4 s, a far one).

use std::cell::RefCell;

use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording, Run};
use rune::{Env, Key, Tx};

use super::{HZ, SIZE, Stage, cell, film, style, times};
use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::test_support::scene::SCREEN;
use crate::test_support::terminal::Replica;
use crate::ui::element_keys;

thread_local! {
    /// The cell's server, answering `after` frames late.
    static SERVER: RefCell<Option<(Replica, u32)>> = const { RefCell::new(None) };
}

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("switch/header@4", || header(4)),
        // Just past the wait that shows a row's spinner: it must hold, not blink.
        cell("switch/header@24", || header(24)),
        cell("switch/header@48", || header(48)),
        cell("switch/row@4", || row(4)),
        cell("switch/row@48", || row(48)),
        cell("switch/key-next@4", || key_next(4)),
        cell("switch/key-next@48", || key_next(48)),
        cell("switch/palette@4", || palette(4)),
        cell("switch/palette@48", || palette(48)),
        cell("switch/back-and-forth@4", || back_and_forth(4)),
        cell("switch/back-and-forth@48", || back_and_forth(48)),
    ]
}

pub(super) fn allow() -> Vec<AllowRow> {
    const SWAP: &str = "a session switch swaps the stage's content and the \
                        titlebar's caption in the frame the new session's \
                        grid lands, as a terminal's tab does: no grid or \
                        name scales or crossfades into another";
    const AT_ONCE: &str = "the palette shows whole in the frame its key lands and \
                           goes whole in the frame its pick does \
                           (`motion::family::menu`, `chrome::allow`)";
    vec![
        AllowRow::new(
            "pop-in",
            "terminal/stage-",
            "switch/|sidebar/row-picked",
            SWAP,
        )
        .max(17),
        AllowRow::new(
            "pop-out",
            "terminal/stage-",
            "switch/|sidebar/row-picked",
            SWAP,
        )
        .max(17),
        AllowRow::new(
            "pop-in",
            "titlebar-place/session-",
            "switch/|sidebar/row-picked",
            SWAP,
        )
        .max(17),
        AllowRow::new(
            "pop-out",
            "titlebar-place/session-",
            "switch/|sidebar/row-picked",
            SWAP,
        )
        .max(17),
        AllowRow::new("pop-in", "/palette-scrim", "switch/palette", AT_ONCE).max(2),
        AllowRow::new("pop-out", "/palette-scrim", "switch/palette", AT_ONCE).max(2),
        AllowRow::new(
            "pixel-jitter",
            "select-session-3/",
            "switch/palette",
            "the session the palette switches to takes the picked row's look, \
             and its name lands on the next device pixel as it does; the row \
             itself holds still (Rune's pixel-jitter check since rune#5320)",
        )
        .max(2),
        AllowRow::new(
            "fade-snap",
            "session-",
            "switch/",
            "a session's new-pane and close buttons show the moment the pointer \
         is on its header, as AppKit's hover controls do; they fade out as \
         it leaves",
        )
        .max(9),
    ]
}

/// The window's poll as the app runs it, after the server's frame.
fn poll(desk: &mut Desk, clock: f64, tx: &mut Tx) -> bool {
    SERVER.with_borrow(|server| {
        if let Some((replica, after)) = server {
            replica.serve(*after);
        }
    });
    desk.poll(clock, tx)
}

/// `budget` (terminals 1 and 4) on screen beside `s2` (2 and 5) and `s3`
/// (3 and 6), whose server answers a stream request `after` frames late.
pub(super) fn stage(after: u32) -> Stage {
    let mut replica = Replica::home_only(120, 40, 6, 3);
    replica.feed(SCREEN);
    let mut desk = replica.window();
    desk.settings.motion = style();
    desk.show(&ResourceId::local(1), "budget");
    SERVER.set(Some((replica, after)));
    let spec = rune::AppSpec {
        setup: None,
        poll: Some(poll),
        ..crate::app_spec(SIZE, SIZE)
    };
    let mut rt = rune::App::new(spec)
        .init(move || desk)
        .headless_runtime(SIZE, Env::new(true, crate::test_support::SCALE));
    rt.frame(0.0);
    rt.update(|d, _| d.note_row_order());
    let mut run = Run::new(rt, HZ);
    run.idle(1.5);
    let film = film::Film::start(&mut run);
    let meter = film.is_none().then(|| times::Meter::start(&mut run));
    let mut stage = Stage { run, film, meter };
    stage.step();
    stage
}

/// How long a switch is given to land and settle: its latency, then a
/// second.
fn settle(s: &mut Stage, after: u32) {
    s.play(f64::from(after) / HZ + 1.0);
}

fn tap(s: &mut Stage, key: &str, after: u32) {
    s.run.act(&format!("tap {key}"), |rt| Run::tap(rt, key));
    settle(s, after);
}

fn shows(s: &Stage, id: u32) {
    assert_eq!(
        s.run.rt.state.shown_resource(),
        Some(&ResourceId::local(id)),
        "the switch landed"
    );
}

fn header(after: u32) -> Recording {
    let mut s = stage(after);
    tap(&mut s, &element_keys::select_session(2), after);
    shows(&s, 2);
    s.done()
}

fn row(after: u32) -> Recording {
    let mut s = stage(after);
    tap(
        &mut s,
        &element_keys::sidebar_row(&ResourceId::local(5)),
        after,
    );
    shows(&s, 5);
    s.done()
}

fn key_next(after: u32) -> Recording {
    let mut s = stage(after);
    let secs = f64::from(after) / HZ + 1.0;
    // Linux binds no chord to Next Session; there the palette's command
    // runs the same step.
    let chorded =
        crate::keys::command(Shortcut::NextSession).is_some_and(|c| !c.chords().is_empty());
    if chorded {
        s.press(Shortcut::NextSession, secs);
    } else {
        s.act("NextSession", |rt| {
            rt.update(|d, tx| {
                // As the palette's pick runs it: an animated commit.
                tx.animated();
                d.shortcut(Shortcut::NextSession, tx);
            });
        });
        s.play(secs);
    }
    shows(&s, 2);
    s.done()
}

fn palette(after: u32) -> Recording {
    let mut s = stage(after);
    s.press(Shortcut::SwitchSession, 0.4)
        .type_words("s3", 0.08, 0.3)
        .tap_key(Key::Enter, f64::from(after) / HZ + 1.0);
    shows(&s, 3);
    s.done()
}

fn back_and_forth(after: u32) -> Recording {
    let mut s = stage(after);
    tap(&mut s, &element_keys::select_session(2), after);
    tap(&mut s, &element_keys::select_session(1), after);
    // Warm now: back in the frame of the click.
    tap(&mut s, &element_keys::select_session(2), after);
    shows(&s, 2);
    s.done()
}
