//! Trackpad gestures over the panes: a pinch's spread zooms a split pane
//! as the fingers pass the threshold, the pane following them until then,
//! a pinch restores the split, and a two-finger double tap toggles zoom.

use phux_protocol::ids::ResourceId;
use rune::motion_gate::{AllowRow, Job, Recording};
use rune::{GesturePhase, MagnifyEvent};

use super::{Stage, cell, tabs_of};
use crate::desk::Desk;

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![cell("panes/pinch-zoom", pinch_zoom)]
}

pub(super) fn allow() -> Vec<AllowRow> {
    Vec::new()
}

fn key() -> String {
    crate::ui::element_keys::pane_card(&ResourceId::local(1))
}

/// The pinched pane's drawn scale.
fn scale(rt: &rune::Runtime<Desk>) -> f32 {
    let key = key();
    (rt.elements().into_iter())
        .find(|e| e.key.as_deref() == Some(key.as_str()) && !e.exiting)
        .map_or(1.0, |e| e.scale)
}

/// One pinch over `(x, y)`: twenty moves of `delta`, a frame apart. The
/// pane's scale while the fingers lead it, frame by frame.
fn pinch(s: &mut Stage, (x, y): (f32, f32), delta: f32) -> Vec<f32> {
    let at = |delta: f32, phase| MagnifyEvent::new(delta).at(x, y).phase(phase);
    s.run.act("fingers down", |rt| {
        rt.magnify_event(at(0.0, GesturePhase::Began));
    });
    let mut seen = Vec::new();
    for _ in 0..20 {
        s.run.act("pinch", |rt| {
            rt.magnify_event(at(delta, GesturePhase::Moved));
        });
        seen.push(scale(&s.run.rt));
    }
    s.run.act("fingers up", |rt| {
        rt.magnify_event(at(0.0, GesturePhase::Ended));
    });
    s.run.play(1.0);
    seen
}

/// Spread over the left pane of a split until it zooms, pinch it back,
/// then double-tap with two fingers in and out.
fn pinch_zoom() -> Recording {
    let mut s = Stage::arranged(&tabs_of(&[super::panes::two(0.5)], 0));
    let at = s.run.rt.find(&key()).expect("the left pane");
    let spread = pinch(&mut s, at, 0.02);
    assert!(s.run.rt.state.connection.zoomed.is_some(), "spread zooms");
    // Until the threshold (0.25 of 0.4) the pane grows with the fingers.
    let led = &spread[..11];
    assert!(led.windows(2).all(|w| w[1] > w[0]), "{led:?}");
    let at = s.run.rt.find(&key()).expect("the zoomed pane");
    let closed = pinch(&mut s, at, -0.02);
    assert!(s.run.rt.state.connection.zoomed.is_none(), "pinch restores");
    let led = &closed[..11];
    assert!(led.windows(2).all(|w| w[1] < w[0]), "{led:?}");
    for _ in 0..2 {
        let (x, y) = s.run.rt.find(&key()).expect("the pane");
        s.run
            .act("two-finger double tap", |rt| rt.smart_magnify(x, y));
        s.run.play(1.0);
    }
    assert!(s.run.rt.state.connection.zoomed.is_none());
    s.done()
}
