//! A wait shows nothing until it is long enough to notice, then fades in;
//! one over sooner is never drawn, however the window came to draw it.

use std::rc::Rc;

use rune::{Cx, El, Env, Runtime, el};

use super::{SHOW_AFTER, shown};
use crate::ui::tokens::Tokens;

const HZ: f64 = 120.0;

struct Waiting {
    on: bool,
    t: Rc<Tokens>,
}

fn view(s: &Waiting, _: &mut Cx<Waiting>) -> El {
    let root = el().key("root").size(200.0, 100.0);
    if !s.on {
        return root;
    }
    root.child(shown(el().key("wait").size(40.0, 20.0), &s.t))
}

fn window(reduced: bool) -> Runtime<Waiting> {
    let t = Tokens::resolve(&crate::ui::tokens::Inputs {
        reduce_motion: reduced,
        ..crate::ui::tokens::Inputs::system(true)
    });
    let mut rt = Runtime::new(
        Waiting { on: false, t },
        view,
        (200.0, 100.0),
        Env::new(true, 1.0),
    );
    rt.set_system_reduced_motion(reduced);
    rt.frame(0.0);
    rt
}

fn seen(rt: &Runtime<Waiting>) -> Option<f32> {
    rt.elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("wait"))
        .map(|e| e.opacity)
}

/// Run `seconds` a frame at a time; the most the wait was seen.
fn play(rt: &mut Runtime<Waiting>, seconds: f64) -> f32 {
    let mut most = 0.0_f32;
    for _ in 0..crate::num::sat_u32((seconds * HZ).ceil()) {
        rt.frame(1.0 / HZ);
        most = most.max(seen(rt).unwrap_or(0.0));
    }
    most
}

#[test]
fn a_wait_the_window_started_itself_waits_then_fades_in() {
    // An instant commit, as a poll's lands whatever it mounts.
    let mut rt = window(false);
    rt.update(|s, tx| {
        s.on = true;
        tx.instant();
    });
    assert_eq!(play(&mut rt, SHOW_AFTER - 0.02), 0.0, "quiet while short");
    let mut steps = Vec::new();
    for _ in 0..12 {
        rt.frame(3.0 / HZ);
        steps.push(seen(&rt).unwrap_or(0.0));
    }
    assert!(steps.windows(2).all(|w| w[1] >= w[0]), "fades up: {steps:?}");
    assert!(
        steps.iter().any(|o| *o > 0.0 && *o < 1.0),
        "fades, never pops: {steps:?}"
    );
    play(&mut rt, 0.3);
    assert_eq!(seen(&rt), Some(1.0));
}

#[test]
fn a_wait_over_before_its_delay_is_never_drawn() {
    let mut rt = window(false);
    rt.update(|s, _| s.on = true);
    assert_eq!(play(&mut rt, 0.1), 0.0);
    rt.update(|s, _| s.on = false);
    assert_eq!(play(&mut rt, 0.6), 0.0);
}

#[test]
fn reduce_motion_still_waits_for_a_wait_a_person_started() {
    let mut rt = window(true);
    rt.update(|s, tx| {
        s.on = true;
        tx.animated();
    });
    assert_eq!(play(&mut rt, SHOW_AFTER - 0.02), 0.0);
    play(&mut rt, 0.5);
    assert_eq!(seen(&rt), Some(1.0));
}
