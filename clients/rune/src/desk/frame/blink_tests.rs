//! A blinking cursor fades between its phases, comes back solid at once
//! when typing restarts it, and flips without a fade under Reduce Motion.
//! A steady cursor is drawn over the grid too, and focus keeps the rows.

use std::sync::Arc;

use phux_client_runtime::Client;
use rune::Runtime;

use crate::desk::Desk;
use crate::test_support::drive::TICK;

/// A pane whose program asked for a blinking block (DECSCUSR 1).
fn blinking(reduced: bool) -> (Arc<Client>, Runtime<Desk>) {
    let (client, mut rt) = crate::test_support::input_fixture_showing("\x1b[1 q");
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    blink_at(&client, &mut rt, 0.1);
    rt.frame(1.0);
    (client, rt)
}

/// The window's poll reaching `clock`: the blink takes its phase.
fn blink_at(client: &Arc<Client>, rt: &mut Runtime<Desk>, clock: f64) {
    let client = Arc::clone(client);
    rt.update(move |desk, tx| {
        desk.focused = true;
        desk.connection.status = phux_client_runtime::control::Status::Attached;
        desk.clock = clock;
        desk.blink(&client, tx);
    });
}

fn caret(rt: &Runtime<Desk>) -> f32 {
    rt.presented("caret").expect("the cursor").1
}

#[test]
fn a_blinking_cursor_fades_out_and_back_in() {
    let (client, mut rt) = blinking(false);
    assert!((caret(&rt) - 1.0).abs() < 1e-3, "on");
    // The dark phase.
    blink_at(&client, &mut rt, 0.7);
    rt.frame(TICK);
    rt.frame(TICK * 2.0);
    let fading = caret(&rt);
    assert!(fading > 0.0 && fading < 1.0, "fading out: {fading}");
    rt.frame(0.5);
    assert!(caret(&rt) < 1e-3, "out");
    // And the light one.
    blink_at(&client, &mut rt, 1.3);
    rt.frame(TICK);
    rt.frame(TICK * 2.0);
    let rising = caret(&rt);
    assert!(rising > 0.0 && rising < 1.0, "fading in: {rising}");
    rt.frame(0.5);
    assert!((caret(&rt) - 1.0).abs() < 1e-3, "in");
}

#[test]
fn typing_brings_the_cursor_back_solid_at_once() {
    let (client, mut rt) = blinking(false);
    blink_at(&client, &mut rt, 0.7);
    rt.frame(0.5);
    assert!(caret(&rt) < 1e-3);
    rt.update(|desk, _| desk.restart_blink());
    rt.frame(TICK);
    assert!((caret(&rt) - 1.0).abs() < 1e-3, "solid at once");
}

#[test]
fn reduce_motion_blinks_without_a_fade() {
    let (client, mut rt) = blinking(true);
    blink_at(&client, &mut rt, 0.7);
    rt.frame(TICK);
    assert!(caret(&rt) < 1e-3, "off in one frame");
    blink_at(&client, &mut rt, 1.3);
    rt.frame(TICK);
    assert!((caret(&rt) - 1.0).abs() < 1e-3, "on in one frame");
}

/// Lit, the drawn blinking block is the steady one, glyph and all: the
/// letter under it in the cell's own background.
#[test]
fn a_lit_blinking_block_draws_as_a_steady_one() {
    let gpu = crate::test_support::gpu();
    let size = crate::test_support::SIZE;
    let device = (
        crate::num::sat_u32(size.0 * crate::test_support::SCALE),
        crate::num::sat_u32(size.1 * crate::test_support::SCALE),
    );
    let pixels = |output: &str| {
        let (_client, mut rt) = crate::test_support::input_fixture_showing(output);
        rt.update(|desk, _| desk.focused = true);
        rt.frame(0.0);
        rt.frame(1.0);
        crate::ui::offscreen_as_app(gpu, &mut rt, device)
    };
    let differ = |a: &[u8], b: &[u8]| {
        a.chunks(4)
            .zip(b.chunks(4))
            .filter(|(a, b)| a.iter().zip(b.iter()).any(|(x, y)| x.abs_diff(*y) > 2))
            .count()
    };
    let blinking = pixels("\x1b[1 qwords\x1b[3D");
    let steady = pixels("\x1b[2 qwords\x1b[3D");
    let hidden = pixels("\x1b[?25lwords\x1b[3D");
    assert!(differ(&steady, &hidden) > 0, "the cursor draws");
    assert_eq!(differ(&blinking, &steady), 0);
}

/// A blink flip and what it rebuilds: whether the poll asks for a view
/// run, and the grid's phase before and after.
fn flip(output: &str) -> (bool, bool, bool) {
    let (client, mut rt) = crate::test_support::input_fixture_showing(output);
    rt.frame(0.0);
    blink_at(&client, &mut rt, 0.1);
    let view = rt.state.connection.shown.as_ref().and_then(|s| s.view);
    let frame = client.acquire_view(view.expect("a view")).expect("a frame");
    let lit = crate::grid::blink_phase(&frame, rt.state.blink_on);
    let before = rt.state.generation;
    let mut redraw = false;
    rt.update(|desk, tx| {
        desk.clock = 0.7;
        redraw = desk.blink(&client, tx);
    });
    assert_eq!(redraw, rt.state.generation > before);
    let dark = crate::grid::blink_phase(&frame, rt.state.blink_on);
    assert!(!rt.state.blink_on, "the dark phase");
    (redraw, lit, dark)
}

/// The caret owns a blinking cursor: its flip leaves the grid's memo where
/// it was and asks for no view run.
#[test]
fn a_blinking_cursor_leaves_the_grid_alone() {
    let (redraw, lit, dark) = flip("\x1b[1 qwords");
    assert!(!redraw, "no rebuild for the caret's fade");
    assert_eq!(lit, dark, "the grid's memo version holds");
}

/// Text that blinks is the grid's: its flip redraws it.
#[test]
fn blinking_text_blinks_with_the_grid() {
    let (redraw, lit, dark) = flip("\x1b[1 q\x1b[5mwords\x1b[0m");
    assert!(redraw);
    assert!(lit && !dark);
}

/// The grid's rows, by the paths they are drawn at.
fn rows(rt: &Runtime<Desk>) -> Vec<String> {
    let mut rows: Vec<_> = (rt.elements().into_iter())
        .filter(|e| {
            e.path.contains("/grid-") && e.key.as_deref().is_some_and(|k| k.starts_with('r'))
        })
        .map(|e| e.path)
        .collect();
    rows.sort();
    rows
}

/// A steady cursor is the caret's too, whole: focus moving turns it
/// hollow there and leaves every grid row mounted where it was, so the
/// rows never remount as focus goes from pane to pane.
#[test]
fn a_steady_cursor_is_drawn_over_the_grid_and_focus_keeps_the_rows() {
    // DECSCUSR 2: a steady block.
    let (_client, mut rt) = crate::test_support::input_fixture_showing("\x1b[2 qwords");
    rt.update(|desk, _| desk.focused = true);
    rt.frame(0.0);
    assert!((caret(&rt) - 1.0).abs() < 1e-3, "drawn whole");
    let (lit, before) = (rt.presented("cursor"), rows(&rt));
    assert!(lit.is_some() && !before.is_empty());
    rt.update(|desk, _| desk.focused = false);
    rt.frame(TICK);
    assert!((caret(&rt) - 1.0).abs() < 1e-3, "still drawn");
    assert_eq!(rows(&rt), before, "no row remounts");
}

/// What a steady block cursor draws over a cell showing `output`'s last
/// character: the caret's elements under its row.
fn caret_parts(output: &str) -> usize {
    let (_client, mut rt) = crate::test_support::input_fixture_showing(output);
    rt.update(|desk, _| desk.focused = true);
    rt.frame(0.0);
    let caret = (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some("caret"))
        .expect("the cursor")
        .path;
    (rt.elements().into_iter())
        .filter(|e| e.path.starts_with(&format!("{caret}/")))
        .count()
}

/// The block covers its cell's underline and strikethrough as it covers
/// its letter, so it draws them again over itself in the letter's colour.
#[test]
fn a_steady_block_keeps_its_cells_lines() {
    let plain = caret_parts("\x1b[2 qx\x1b[1D");
    assert_eq!(
        caret_parts("\x1b[2 q\x1b[4mx\x1b[0m\x1b[1D"),
        plain + 1,
        "its underline"
    );
    assert_eq!(
        caret_parts("\x1b[2 q\x1b[4;9mx\x1b[0m\x1b[1D"),
        plain + 2,
        "and strikethrough"
    );
}

/// `[rune] cursor-blink = "off"` holds a cursor the program asked to blink
/// steady and wakes for nothing; a faster speed flips sooner.
#[test]
fn the_blink_setting_holds_or_speeds_the_cursor() {
    use phux_config_core::rune::{BlinkSpeed, CursorBlink};
    let (client, mut rt) = blinking(false);
    rt.update(|desk, _| {
        desk.settings.terminal.cursor_blink = CursorBlink::Speed(BlinkSpeed::Off);
    });
    blink_at(&client, &mut rt, 0.7);
    assert!(rt.state.blink_on, "never dark while off");
    rt.update(|desk, _| {
        desk.settings.terminal.cursor_blink = CursorBlink::Speed(BlinkSpeed::Fast);
    });
    blink_at(&client, &mut rt, 0.4);
    assert!(!rt.state.blink_on, "dark by 0.4 s at the fast speed");
    blink_at(&client, &mut rt, 0.71);
    assert!(rt.state.blink_on, "and lit again by 0.7 s");
}
