//! One terminal streams in the real window while the server holds many
//! more, dealt round other sessions: the sidebar lists them all, and every
//! chunk runs the window's poll and a frame. The pane work must not move
//! with the crowd; the poll and frame CPU times it prints are the evidence
//! for what does (thread CPU time, so a loaded host reads the same).
//!
//! What the window lists and the palette ranks is built once per change,
//! not per frame: streamed output changes neither, so the crowd's frames
//! build no list (`rune.addressable_builds`) and, with the palette open,
//! rank nothing until a key changes the query (`rune.palette_ranks`).
//!
//! The frame still grows with the fleet: the sidebar lays out a row a
//! terminal, and each [`Desk::addressable`] call still checks the whole
//! list is current (`addressable_cpu_us`, about 0.1 ms at 1024, a few
//! percent of the frame). What is held is how fast it grows:
//! [`FRAME_US_PER_TERMINAL`].

use std::sync::Arc;

use phux_protocol::caps::ServerCapabilities;
use rune::Runtime;

use super::{SCALE, SIZE, phase, scroll_line};
use crate::desk::Desk;
use crate::perf::{ADDRESSABLE_BUILDS, PALETTE_RANKS};
use crate::test_support::terminal::Replica;

/// This thread's CPU time, in microseconds.
#[cfg(unix)]
#[allow(unsafe_code)]
fn cpu_us() -> f64 {
    let mut now = libc::timespec {
        tv_sec: 0,
        tv_nsec: 0,
    };
    // SAFETY: `now` is a valid timespec for the call to fill.
    unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &raw mut now) };
    now.tv_sec as f64 * 1e6 + now.tv_nsec as f64 / 1e3
}

/// Wall time where there is no thread clock to read.
#[cfg(not(unix))]
fn cpu_us() -> f64 {
    static START: std::sync::LazyLock<std::time::Instant> =
        std::sync::LazyLock::new(std::time::Instant::now);
    START.elapsed().as_secs_f64() * 1e6
}

#[expect(
    clippy::print_stdout,
    reason = "the budget report is this benchmark's output"
)]
fn stream(name: &str, terminals: u32, sessions: u32, palette: bool) -> f64 {
    const FRAMES: u64 = 128;
    let (cols, rows) = (120, 40);
    let capabilities = ServerCapabilities::new();
    let mut replica = Replica::spread(cols, rows, terminals, sessions, capabilities);
    let mut desk = crate::test_support::window();
    desk.connection.client = Some(Arc::clone(&replica.client));
    desk.connection.topology = replica.client.topology();
    desk.connection.layout = Some(phux_client_core::layout::LayoutNode::Leaf(
        replica.terminal.clone(),
    ));
    desk.connection.shown = Some(replica.shown());
    let mut runtime = crate::test_support::app(desk, SIZE, SCALE);
    let mut clock = 0.0;
    // The poll's and the frame's CPU microseconds.
    let mut tick = |runtime: &mut Runtime<Desk>| {
        clock += 1.0 / 60.0;
        let started = cpu_us();
        runtime.update(|desk, tx| {
            desk.poll(clock, tx);
        });
        let polled = cpu_us();
        runtime.frame(1.0 / 60.0);
        (polled - started, cpu_us() - polled)
    };
    tick(&mut runtime);
    replica.feed(&scroll_line(rows, 9999));
    tick(&mut runtime);
    assert_eq!(
        runtime.state.addressable().len(),
        terminals as usize,
        "{name} lists every terminal"
    );
    if palette {
        // Open, then a frame of output for its first poll to settle.
        runtime.update(|desk, _| desk.toggle_palette());
        tick(&mut runtime);
        replica.feed(&scroll_line(rows, 9998));
        tick(&mut runtime);
    }
    let (builds, ranks) = (ADDRESSABLE_BUILDS.get(), PALETTE_RANKS.get());
    let (mut poll, mut frame) = (0.0, 0.0);
    let work = phase(name, FRAMES, |index| {
        replica.feed(&scroll_line(rows, index));
        let (p, f) = tick(&mut runtime);
        poll += p;
        frame += f;
    });
    assert_eq!((work.patched, work.rows), (FRAMES, FRAMES), "{name}");
    assert_eq!(
        (
            ADDRESSABLE_BUILDS.get() - builds,
            PALETTE_RANKS.get() - ranks
        ),
        (0, 0),
        "{name}: streamed output built the list or ranked the palette again"
    );
    assert!(
        !runtime.animating,
        "{name}: output keeps the window drawing"
    );
    if palette {
        let ranks = PALETTE_RANKS.get();
        for letter in ["t", "e", "r", "m", "i"] {
            runtime.key(rune::KeyEvent {
                key: rune::Key::Text(letter.to_owned()),
                mods: rune::Mods::default(),
            });
            tick(&mut runtime);
        }
        assert_eq!(
            PALETTE_RANKS.get() - ranks,
            5,
            "{name}: each key ranks the palette once"
        );
    }
    let line = serde_json::json!({
        "crowd": name,
        "terminals": terminals,
        "poll_cpu_us": (poll / FRAMES as f64).round(),
        "frame_cpu_us": (frame / FRAMES as f64).round(),
        "addressable_cpu_us": addressable_cpu_us(&runtime.state),
    });
    println!("{line}");
    frame / FRAMES as f64
}

/// One unchanged [`Desk::addressable`] call's CPU microseconds, over many.
fn addressable_cpu_us(desk: &Desk) -> f64 {
    const CALLS: u32 = 64;
    let started = cpu_us();
    for _ in 0..CALLS {
        std::hint::black_box(desk.addressable());
    }
    ((cpu_us() - started) / f64::from(CALLS) * 10.0).round() / 10.0
}

/// What each idle terminal of the fleet may add to a streamed frame, in
/// CPU microseconds. Measured at about 45 (`crowd_1` 2.3 ms, `crowd_1024`
/// 48.8 ms per frame, this crate unoptimized as the test build has it);
/// the headroom is for slower hosts. A frame whose cost a terminal
/// tripled breaks it; a list rebuilt per frame, too small a share to
/// show here, the counters catch.
const FRAME_US_PER_TERMINAL: f64 = 150.0;

pub(super) fn phases() {
    let one = stream("crowd_1", 1, 1, false);
    stream("crowd_256", 256, 16, false);
    let fleet = stream("crowd_1024", 1024, 64, false);
    stream("crowd_palette", 1024, 64, true);
    let per_terminal = (fleet - one) / 1023.0;
    assert!(
        per_terminal < FRAME_US_PER_TERMINAL,
        "each idle terminal adds {per_terminal:.1} us to a streamed frame \
         ({one:.0} us with one, {fleet:.0} us with 1024), past {FRAME_US_PER_TERMINAL}"
    );
}
