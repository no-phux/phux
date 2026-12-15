//! The headless budget: a benchmark's phases and bytes, through a real
//! runtime client and a real Rune view build, with no window and no server.
//!
//! Each tick feeds output, marks the view stale and runs one Rune frame. The
//! counters are exact work budgets, so a scroll that rebuilds every row fails
//! `cargo test`. Times are evidence, not budgets: `cargo test --release
//! perf_budget -- --nocapture` prints one JSON line per phase.
//!
//! The counters are process-wide and other tests bump them, so `perf_budget`
//! runs itself alone in a child process of this test binary.
//!
//! `window_stream` draws the real window (sidebar, tabs, status line, one
//! pane), so chrome that starts rebuilding a pane shows up there too.
//! The same embedded fixture checks key delivery through that window.
//! `crowd` streams through that window's poll too, beside a thousand idle
//! terminals in other sessions.

use std::fmt::Write as _;
use std::sync::Arc;
use std::time::Instant;

use phux_client_runtime::{Client, ViewId};
use phux_perf::{MetricValue, PerfReport};
use phux_protocol::ids::ResourceId;
use phux_protocol::wire::frame::FrameKind;
use rune::{Cx, El, Env, Runtime, row};

use super::{DEFAULT_FONT_SIZE, Ink, Metrics, paint};
use crate::perf;

mod crowd;

use crate::test_support::terminal::{FILL, Replica};
use crate::test_support::{SCALE, SIZE, input_fixture};

/// The bench's whole view: panes side by side, nothing else.
struct Panes {
    client: Arc<Client>,
    views: Vec<ViewId>,
    metrics: Metrics,
    tick: u64,
    /// How the grids speak to a screen reader: none by default, as without
    /// assistive technology.
    reader: super::Reader,
}

fn panes(state: &Panes, _: &mut Cx<Panes>) -> El {
    let mut out = row();
    for view in &state.views {
        perf::RENDERS.incr();
        let frame = state.client.acquire_view(*view).expect("a frame");
        let selection = crate::theme::Selection::system();
        out = out.child(paint(
            &frame,
            (true, true),
            &state.metrics,
            Ink::plain(selection),
            false,
            state.reader,
        ));
    }
    out
}

fn counter(report: &PerfReport, name: &str) -> u64 {
    match report.metric(name).map(|metric| &metric.value) {
        Some(MetricValue::Counter(value)) => *value,
        _ => panic!("{name} is not a counter"),
    }
}

/// One phase's work.
#[derive(Debug, PartialEq, Eq)]
struct Work {
    reused: u64,
    patched: u64,
    rows: u64,
    shaped: u64,
}

/// Run `tick` `frames` times; print the phase's line and return its work.
#[expect(
    clippy::print_stdout,
    reason = "the budget report is this benchmark's output"
)]
fn phase(name: &str, frames: u64, mut tick: impl FnMut(u64)) -> Work {
    let snapshot = || phux_perf::snapshot("client", perf::TABLE, std::time::Duration::ZERO);
    let before = snapshot();
    let mut micros = Vec::with_capacity(usize::try_from(frames).unwrap());
    for index in 0..frames {
        let started = Instant::now();
        tick(index);
        micros.push(started.elapsed().as_secs_f64() * 1_000_000.0);
    }
    let delta = snapshot().delta(&before);
    micros.sort_by(f64::total_cmp);
    let work = Work {
        reused: counter(&delta, "rune.prepare_reused"),
        patched: counter(&delta, "rune.prepare_patched"),
        rows: counter(&delta, "rune.rows_built"),
        shaped: counter(&delta, "rune.shaped"),
    };
    let mean = micros.iter().sum::<f64>() / micros.len() as f64;
    let prepare = match delta.metric("rune.prepare").map(|metric| &metric.value) {
        Some(MetricValue::Histogram(value)) => value.mean(),
        _ => panic!("rune.prepare is not a histogram"),
    };
    let line = serde_json::json!({
        "phase": name,
        "frames": frames,
        "scene": {
            "reused": work.reused,
            "patched": work.patched,
            "rows": work.rows,
            "shaped_lines": work.shaped,
        },
        "prepare_us": prepare,
        "tick_us": {
            "mean": mean.round(),
            "p50": micros[micros.len() / 2].round(),
            "p99": micros[micros.len() * 99 / 100].round(),
        },
    });
    println!("{line}");
    work
}

fn work(reused: u64, patched: u64, rows: u64, shaped: u64) -> Work {
    Work {
        reused,
        patched,
        rows,
        shaped,
    }
}

fn scroll_line(row: u16, index: u64) -> String {
    format!("\x1b[{row};1H{index:04} {FILL}\r\n")
}

fn fixture(cols: u16, rows: u16, terminals: u32) -> (Replica, Runtime<Panes>) {
    let replica = Replica::new(cols, rows, terminals);
    let state = Panes {
        client: Arc::clone(&replica.client),
        views: replica.views.clone(),
        metrics: Metrics::new(DEFAULT_FONT_SIZE, SCALE),
        tick: 0,
        reader: super::Reader::Off,
    };
    let mut runtime = crate::test_support::runtime(state, panes, SIZE, Env::new(true, SCALE));
    runtime.state.metrics =
        rune::text::lend(&mut runtime.text, || Metrics::new(DEFAULT_FONT_SIZE, SCALE));
    runtime.frame(0.0);
    (replica, runtime)
}

#[test]
fn fixture_metrics_match_the_runtime_font_advance() {
    let _fonts = rune::text::with_families(super::FAMILIES.0, "Inter");
    let (_, mut runtime) = fixture(80, 24, 1);
    let style = runtime.state.metrics.style(false, false).tracking(0.0);
    let natural = runtime
        .text
        .layout_rich("MMMMMMMMMM", &[], style, 1.0, None)
        .full_width()
        / 10.0;
    let expected = (natural * SCALE).round().max(1.0) / SCALE;
    assert!(natural > 0.0, "the runtime font shapes real advances");
    assert_eq!(
        runtime.state.metrics.cell_w, expected,
        "cached metrics use the runtime's fonts, not the preceding family override"
    );
}

fn draw(runtime: &mut Runtime<Panes>) {
    runtime.update(|state, _| state.tick += 1);
    runtime.frame(1.0 / 60.0);
}

/// Every row changes, as in cmatrix: printable ASCII stamped by the frame.
fn redraw(rows: u16, cols: u16, index: u64) -> String {
    (0..u64::from(rows)).fold(String::new(), |mut out, row| {
        let line: String = (0..u64::from(cols) - 1)
            .map(|col| char::from(b' ' + ((index + row * 7 + col * 11) % 95) as u8))
            .collect();
        let _ = write!(out, "\x1b[{};1H{line}", row + 1);
        out
    })
}

/// The node of `tree` whose role is `role`, depth first.
fn with_role<'a>(tree: &'a serde_json::Value, role: &str) -> Option<&'a serde_json::Value> {
    if tree["role"] == role {
        return Some(tree);
    }
    let children = tree["children"].as_array()?;
    children.iter().find_map(|child| with_role(child, role))
}

#[test]
fn a_screen_reader_reads_the_screen_as_one_read_only_text_area() {
    let (mut replica, mut runtime) = fixture(40, 5, 1);
    runtime.update(|state, _| state.reader = super::Reader::Value);
    replica.feed("\x1b[2J\x1b[Hhello\r\n  world");
    draw(&mut runtime);
    let tree = runtime.accessibility_json();
    let terminal = with_role(&tree, "terminal").expect("a terminal node");
    assert_eq!(terminal["value"], "hello\n  world");
    let states = terminal["states"].as_array().expect("states");
    assert!(states.iter().any(|s| s == "read-only"), "{states:?}");
    // The glyph runs are drawing: the words are the text area's, once.
    assert_eq!(tree.to_string().matches("hello").count(), 1, "{tree}");
}

fn terminal_phases() {
    const FRAMES: u64 = 128;
    let (mut replica, mut runtime) = fixture(80, 24, 1);
    let cached = phase("cached", FRAMES, |_| draw(&mut runtime));
    assert_eq!(cached, work(FRAMES, 0, 0, 0), "cached");
    // The cursor moves to the sparse row first: it is one row after that.
    replica.feed("\x1b[13;1HY");
    draw(&mut runtime);
    let sparse = phase("sparse", FRAMES, |index| {
        let letter = if index % 2 == 0 { 'X' } else { 'Y' };
        replica.feed(&format!("\x1b[13;1H{letter}"));
        draw(&mut runtime);
    });
    // The row flips between two contents; Rune keeps the other one's
    // build, so only the first X is built.
    assert_eq!((sparse.patched, sparse.rows), (FRAMES, 1), "sparse");
    let ascii = phase("ascii_redraw", FRAMES, |index| {
        replica.feed(&redraw(24, 80, index));
        draw(&mut runtime);
    });
    // The redraw pattern comes round again, and Rune keeps the rows it
    // built for it: only the first rounds build theirs.
    assert_eq!((ascii.patched, ascii.rows), (FRAMES, 95), "ascii");
    // One line settles the cursor on the bottom row, as in every scroll below.
    replica.feed(&scroll_line(24, 9999));
    draw(&mut runtime);
    let scroll = phase("scroll", FRAMES, |index| {
        replica.feed(&scroll_line(24, index));
        draw(&mut runtime);
    });
    assert_eq!((scroll.patched, scroll.rows), (FRAMES, FRAMES), "scroll");
    assert!(!runtime.animating, "renamed rows stay still");
}

fn wide_phases() {
    const FRAMES: u64 = 64;
    let (mut replica, mut runtime) = fixture(200, 60, 1);
    let cached = phase("wide_cached", FRAMES, |_| draw(&mut runtime));
    assert_eq!(cached, work(FRAMES, 0, 0, 0), "wide_cached");
    let redrawn = phase("wide_redraw", FRAMES, |index| {
        replica.feed(&redraw(60, 200, index));
        draw(&mut runtime);
    });
    // The pattern repeats, and Rune keeps every row it built for it; the
    // cursor, drawn over the grid, never makes a row new.
    assert_eq!(redrawn.rows, 95, "wide_redraw");
    replica.feed(&scroll_line(60, 9999));
    draw(&mut runtime);
    let scroll = phase("wide_scroll", FRAMES, |index| {
        replica.feed(&scroll_line(60, index));
        draw(&mut runtime);
    });
    assert_eq!(scroll.rows, FRAMES, "wide_scroll");
}

/// One pane streams beside an idle one: the idle pane is never prepared.
fn split_phase() {
    const FRAMES: u64 = 128;
    let (mut replica, mut runtime) = fixture(80, 40, 2);
    replica.feed(&scroll_line(40, 9999));
    draw(&mut runtime);
    let split = phase("split_stream", FRAMES, |index| {
        replica.feed(&scroll_line(40, index));
        draw(&mut runtime);
    });
    assert_eq!(split, work(FRAMES, FRAMES, FRAMES, FRAMES), "split_stream");
}

/// The real window around one streaming terminal.
fn window_phase() {
    const FRAMES: u64 = 128;
    let (cols, rows) = (120, 40);
    let mut replica = Replica::new(cols, rows, 1);
    let mut desk = crate::test_support::window();
    replica.show(&mut desk);
    let mut runtime = crate::test_support::app(desk, SIZE, SCALE);
    runtime.frame(0.0);
    replica.feed(&scroll_line(rows, 9999));
    runtime.update(|desk, _| desk.generation += 1);
    runtime.frame(1.0 / 60.0);
    let plates = perf::PLATES.get();
    let stream = phase("window_stream", FRAMES, |index| {
        replica.feed(&scroll_line(rows, index));
        runtime.update(|desk, _| desk.generation += 1);
        runtime.frame(1.0 / 60.0);
    });
    assert_eq!((stream.patched, stream.rows), (FRAMES, FRAMES), "window");
    // The ground's dither plate is thousands of cells: built once for the
    // window's size, never again for a streamed frame.
    assert_eq!(
        perf::PLATES.get() - plates,
        0,
        "plates built while streaming"
    );
    assert!(!runtime.animating, "output doesn't keep the window drawing");
    // A live resize: the window's corner dragged a point a frame, in and
    // back. The chrome lays out again every frame; the grid keeps its rows
    // until the server answers with the new size, so the drag itself never
    // rebuilds or reshapes a terminal. `tick_us` is the jank record. The
    // programs hear a few sizes a second, not one a frame, and the exact
    // last one once the corner rests (`desk::frame::coalesce`).
    let sent = perf::RESIZES_SENT.get();
    let resize = phase("window_resize", FRAMES, |index| {
        let step = f32::from(u8::try_from(index % 32).expect("under 32"));
        runtime.update(|desk, _| desk.set_clock(2.0 + index as f64 / 60.0));
        runtime.set_viewport((SIZE.0 - step, SIZE.1 - step / 2.0), SCALE);
        runtime.frame(1.0 / 60.0);
    });
    assert_eq!((resize.rows, resize.shaped), (0, 0), "window_resize");
    let during = perf::RESIZES_SENT.get() - sent;
    let seconds = FRAMES as f64 / 60.0;
    let most = crate::num::sat_u64(seconds / crate::desk::Desk::RESIZE_EVERY) + 2;
    assert!(
        (1..=most).contains(&during),
        "{during} sizes sent, {most} at most"
    );
    runtime.update(|desk, _| {
        desk.set_clock(3.0 + seconds);
        desk.fit_now();
    });
    let desk = &runtime.state;
    let terminal = desk.shown_resource().expect("a terminal");
    let area = desk.pane_area(terminal).expect("laid out");
    assert_eq!(
        desk.last_fit(terminal),
        Some(desk.metrics().fit(area)),
        "the size at rest is the window's"
    );
}

/// A Kitty transmit-and-place of a 128x128 image whose colour `index` picks,
/// as image 1 placement 1 over 40x20 cells at the top left: each call
/// replaces the last, as an animating program does.
fn kitty_frame(index: u64) -> String {
    const SIDE: usize = 128;
    let shade = index.to_le_bytes()[0];
    let rgba: Vec<u8> = [shade, 255 - shade, 128, 255].repeat(SIDE * SIDE);
    format!(
        "\x1b[1;1H\x1b_Ga=T,f=32,s={SIDE},v={SIDE},i=1,p=1,c=40,r=20,C=1,q=2;{}\x1b\\",
        base64(&rgba)
    )
}

fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, b)| n | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() {
                char::from(ALPHABET[(n >> (18 - 6 * i) & 63) as usize])
            } else {
                '='
            });
        }
    }
    out
}

/// A screen of Cyrillic shapes a run per word, as ASCII does, not one
/// clipped element per letter.
fn scripts_phase() {
    const ROWS: u16 = 40;
    const LINE: &str = "привет мир это строка текста";
    let words = u64::try_from(LINE.split(' ').count()).expect("a few words");
    let (mut replica, mut runtime) = fixture(80, ROWS, 1);
    let style = runtime.state.metrics.style(false, false);
    let fits = rune::text::lend(&mut runtime.text, || super::glyphs::fits_cell('п', style));
    let streamed = phase("cyrillic_redraw", 1, |index| {
        let screen = (1..=ROWS).fold(String::new(), |mut out, row| {
            let _ = write!(out, "\x1b[{row};1H{index:02}{row:02} {LINE}");
            out
        });
        replica.feed(&screen);
        draw(&mut runtime);
    });
    assert_eq!(streamed.rows, u64::from(ROWS), "cyrillic_redraw rows");
    // The row number is one more run before the words.
    let runs = u64::from(ROWS) * (words + 1);
    if fits {
        assert!(streamed.shaped <= runs, "{} > {runs}", streamed.shaped);
    } else {
        // A face without Cyrillic sets each letter alone, fitted.
        assert!(streamed.shaped > runs, "{}", streamed.shaped);
    }
}

/// A still image is uploaded once however often the pane redraws; a looping
/// animation once per new frame. `tick_us` is the pacing record.
fn image_phases() {
    const FRAMES: u64 = 120;
    let (mut replica, mut runtime) = fixture(80, 24, 1);
    replica.feed(&kitty_frame(0));
    draw(&mut runtime);
    let uploads = || perf::IMAGE_UPLOADS.get();
    let before = uploads();
    let still = phase("image_still", FRAMES, |index| {
        let letter = if index % 2 == 0 { 'X' } else { 'Y' };
        replica.feed(&format!("\x1b[24;1H{letter}"));
        draw(&mut runtime);
    });
    assert_eq!(still.patched, FRAMES, "image_still redraws the pane");
    assert_eq!(uploads() - before, 0, "image_still uploads nothing again");
    let before = uploads();
    phase("image_animation", FRAMES, |index| {
        replica.feed(&kitty_frame(index + 1));
        draw(&mut runtime);
    });
    assert_eq!(uploads() - before, FRAMES, "one upload per animation frame");
}

/// Set in the child that does the measuring.
const ALONE: &str = "RUNE_BUDGET_ALONE";

#[test]
fn non_typing_keys_follow_runtime_input_and_stop_at_settings() {
    use phux_protocol::input::key::{KeyAction, ModSet, PhysicalKey};
    use rune::{Key, KeyEvent, Mods};

    let (client, mut runtime) = input_fixture();
    runtime.frame(0.0);
    for (key, physical) in [
        (Key::Insert, PhysicalKey::Insert),
        (Key::PrintScreen, PhysicalKey::PrintScreen),
        (Key::ScrollLock, PhysicalKey::ScrollLock),
        (Key::Pause, PhysicalKey::Pause),
    ] {
        for sheet_open in [false, true] {
            runtime.update(|desk, _| desk.settings_open = sheet_open);
            let _ = client.take_outbound();
            runtime.key(KeyEvent {
                key: key.clone(),
                // Alt, not Shift: Shift+Insert is Paste, what Omarchy's
                // Super+V sends a terminal.
                mods: Mods {
                    alt: true,
                    ..Mods::default()
                },
            });
            runtime.frame(1.0 / 60.0);
            let sent: Vec<_> = client
                .take_outbound()
                .iter()
                .filter_map(
                    |bytes| match FrameKind::decode(bytes).expect("decode input").0 {
                        FrameKind::InputKey { terminal_id, event } => Some((terminal_id, event)),
                        _ => None,
                    },
                )
                .collect();
            if sheet_open {
                assert!(sent.is_empty(), "{key:?} went through Settings");
            } else {
                assert_eq!(sent.len(), 1, "{key:?}");
                let (terminal, event) = &sent[0];
                assert_eq!(terminal, &ResourceId::local(1));
                assert_eq!(event.key, physical);
                assert_eq!(event.action, KeyAction::Press);
                assert_eq!(event.mods, ModSet::ALT);
                assert_eq!(event.text, None);
            }
        }
    }
}

#[test]
#[expect(
    clippy::print_stdout,
    reason = "the budget report is this benchmark's output"
)]
fn perf_budget() {
    if std::env::var_os(ALONE).is_some() {
        terminal_phases();
        wide_phases();
        split_phase();
        window_phase();
        image_phases();
        scripts_phase();
        crowd::phases();
        return;
    }
    let module = module_path!().split_once("::").map_or("", |(_, rest)| rest);
    let binary = std::env::current_exe().expect("the test binary");
    let output = std::process::Command::new(binary)
        .args(["--exact", &format!("{module}::perf_budget"), "--nocapture"])
        .env(ALONE, "1")
        .output()
        .expect("the budget runs");
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(
        output.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&output.stderr)
    );
    // A renamed module would match no test and pass with nothing measured.
    assert!(stdout.contains("crowd_1024"), "no budget ran: {stdout}");
    for line in stdout.lines().filter(|line| line.starts_with('{')) {
        println!("{line}");
    }
}
