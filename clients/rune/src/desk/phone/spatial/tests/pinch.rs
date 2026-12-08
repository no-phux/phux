//! Text size by pinch through the native host: the canvas follows the
//! fingers with nothing laid out, measured or refit, ticking as it passes
//! each size, and the text size steps once as the fingers lift.

use super::*;
use crate::desk::phone::haptics::Feedback;
use crate::grid::{MAX_FONT_SIZE, MIN_FONT_SIZE};
use phux_client_runtime::Client;
use phux_protocol::wire::frame::FrameKind;
use rune::Runtime;

const FRAME: f64 = 1.0 / 120.0;

fn resizes(client: &Client) -> usize {
    let resize = |frame: &FrameKind| matches!(frame, FrameKind::ResizeTerminal { .. });
    outbound(client)
        .iter()
        .filter(|frame| resize(frame))
        .count()
}

fn width(rt: &Runtime<Desk>) -> f32 {
    rt.presented("phone-canvas-zoom").expect("a canvas").0[2]
}

fn pinch(rt: &mut Runtime<Desk>, phase: rune::TouchPhase, scale: f32, at: (f32, f32)) {
    crate::mobile::pinch(rt, phase, scale, at.0, at.1);
    rt.frame(FRAME);
}

#[test]
fn a_pinch_scales_the_text_live_and_steps_its_size_once_on_the_lift() {
    let (client, mut rt) = fixture(true);
    settle_springs(&mut rt);
    let _ = (resizes(&client), rt.take_haptics());
    let (size, cell) = (rt.state.settings.font_size, rt.state.metrics().cell_h);
    let fitted = rt.state.connection.fitted[&id(1)];
    let (rest, at) = (width(&rt), rt.find("phone-canvas").unwrap());
    pinch(&mut rt, Started, 1.0, at);
    let commits = rt.stats.commits;
    let mut ticks = 0;
    for step in 1..=20u8 {
        let scale = 1.0 + 0.5 * f32::from(step) / 20.0;
        pinch(&mut rt, Moved, scale, at);
        let drawn = width(&rt) / rest;
        assert!((drawn / scale - 1.0).abs() < 0.01, "{drawn} for {scale}");
        assert!((rt.state.settings.font_size - size).abs() < f32::EPSILON);
        assert!((rt.state.metrics().cell_h - cell).abs() < f32::EPSILON);
        assert_eq!(rt.state.connection.fitted[&id(1)], fitted);
        ticks += usize::from(Feedback::taken(&mut rt) == Some(Feedback::Step));
    }
    assert_eq!(rt.stats.commits, commits, "a move ran the view");
    assert!(ticks >= 3, "{ticks} sizes passed under the fingers");
    assert_eq!(resizes(&client), 0, "no refit mid-gesture");

    // The app's poll: the settle and the refit's wait run on it.
    rt.poll = Some(Desk::poll);
    pinch(&mut rt, Ended, 1.5, at);
    let lands = (size * 1.5).round().clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
    assert!((rt.state.settings.font_size - lands).abs() < f32::EPSILON);
    assert!(rt.state.metrics().cell_h > cell);
    // The text at its new size, still drawn where the fingers left it.
    let drawn = width(&rt) / rest;
    assert!((drawn - 1.5 * size / lands).abs() < 0.01, "{drawn}");
    for _ in 0..240 {
        rt.frame(FRAME);
    }
    assert!((width(&rt) - rest).abs() < 0.5, "settles at its own size");
    assert_ne!(rt.state.connection.fitted[&id(1)], fitted);
    assert_eq!(resizes(&client), 1, "one refit for the gesture");
}

#[test]
fn a_cancelled_pinch_springs_back_and_changes_nothing() {
    let (client, mut rt) = fixture(true);
    rt.poll = Some(Desk::poll);
    settle_springs(&mut rt);
    let _ = resizes(&client);
    let size = rt.state.settings.font_size;
    let (rest, at) = (width(&rt), rt.find("phone-canvas").unwrap());
    pinch(&mut rt, Started, 1.0, at);
    pinch(&mut rt, Moved, 0.6, at);
    assert!(width(&rt) < rest);
    pinch(&mut rt, Cancelled, 0.6, at);
    for _ in 0..240 {
        rt.frame(FRAME);
    }
    assert!((width(&rt) - rest).abs() < 0.5);
    assert!((rt.state.settings.font_size - size).abs() < f32::EPSILON);
    assert_eq!(resizes(&client), 0);
}
