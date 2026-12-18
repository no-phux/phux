//! A wait shows nothing until it is long enough to notice, then fades in;
//! one over sooner is never drawn, however the window came to draw it,
//! and under Reduce Motion as much as without.

use rune::{Cx, El, Env, Runtime, el};

use super::{SHOW_AFTER, shown};
use crate::desk::Desk;
use crate::ui::tokens::{Inputs, Tokens};

const HZ: f64 = 120.0;

#[test]
fn desktop_indicator_sleeps_between_samples_and_stops_when_still() {
    use crate::ui::Paint;
    use phux_config_core::rune::MotionStyle;

    fn indicator(inputs: &Inputs, _: &mut Cx<Inputs>) -> El {
        let t = Tokens::resolve(inputs);
        el().size(100.0, 100.0).child(super::indicator(
            t.icon.size.sm,
            t.roles.text.dim.paint(),
            &t,
        ))
    }

    let mut rt = Runtime::new(
        Inputs::system(true),
        indicator,
        (100.0, 100.0),
        Env::new(true, 1.0),
    );
    assert!(!rt.frame(0.0), "no display-rate redraw");
    let due = rt.wake_deadline().expect("active loader");
    assert!((due - 1.0 / 24.0).abs() < 1e-6);
    let commits = rt.stats.commits;
    assert!(!rt.frame(due));
    assert_eq!(rt.stats.commits, commits, "rotation needs no view rebuild");

    for inputs in [
        Inputs {
            active: false,
            ..Inputs::system(true)
        },
        Inputs {
            reduce_motion: true,
            ..Inputs::system(true)
        },
        Inputs {
            motion: MotionStyle::Off,
            ..Inputs::system(true)
        },
    ] {
        let mut rt = Runtime::new(inputs, indicator, (100.0, 100.0), Env::new(true, 1.0));
        assert!(!rt.frame(0.0));
        assert_eq!(rt.wake_deadline(), None);
    }
}

/// A window with one wait in it while Settings is open: the flag stands in
/// for whatever state a real wait follows.
fn view(d: &Desk, cx: &mut Cx<Desk>) -> El {
    let t = Tokens::resolve(&Inputs {
        reduce_motion: cx.is_reduced_motion(),
        ..Inputs::system(true)
    });
    let root = el().key("root").size(200.0, 100.0);
    if !d.settings_open {
        return root;
    }
    root.child(shown(el().key("wait").size(40.0, 20.0), &d.waits, &t))
}

/// The window, and its clock as its poll last saw it.
struct Window {
    rt: Runtime<Desk>,
    clock: f64,
}

impl Window {
    fn new(reduced: bool) -> Self {
        let mut rt = crate::test_support::runtime(
            crate::test_support::window(),
            view,
            (200.0, 100.0),
            Env::new(true, 1.0),
        );
        rt.set_system_reduced_motion(reduced);
        rt.frame(0.0);
        Self { rt, clock: 0.0 }
    }

    /// A frame, then the poll the window's wake brings: its clock, and the
    /// waits it finds due.
    fn frame(&mut self, dt: f64) {
        self.rt.frame(dt);
        self.clock += dt;
        let clock = self.clock;
        self.rt.update_if(|d, _| {
            d.set_clock(clock);
            d.waits.tend(clock)
        });
    }

    fn seen(&self) -> Option<f32> {
        (self.rt.elements().into_iter())
            .find(|e| e.key.as_deref() == Some("wait"))
            .map(|e| e.opacity)
    }

    /// Run `seconds` a frame at a time; the most the wait was seen.
    fn play(&mut self, seconds: f64) -> f32 {
        let mut most = 0.0_f32;
        for _ in 0..crate::num::sat_u32((seconds * HZ).ceil()) {
            self.frame(1.0 / HZ);
            most = most.max(self.seen().unwrap_or(0.0));
        }
        most
    }

    /// Mount or unmount the wait in a commit no input caused, as a poll's.
    fn waiting(&mut self, on: bool) {
        self.rt.update(|d, tx| {
            d.settings_open = on;
            tx.instant();
        });
    }
}

#[test]
fn a_wait_the_window_started_itself_waits_then_fades_in() {
    let mut w = Window::new(false);
    w.waiting(true);
    assert_eq!(w.play(SHOW_AFTER - 0.02), 0.0, "quiet while short");
    let mut steps = Vec::new();
    for _ in 0..12 {
        w.frame(3.0 / HZ);
        steps.push(w.seen().unwrap_or(0.0));
    }
    assert!(
        steps.windows(2).all(|p| p[1] >= p[0]),
        "fades up: {steps:?}"
    );
    assert!(
        steps.iter().any(|o| *o > 0.0 && *o < 1.0),
        "fades, never pops: {steps:?}"
    );
    w.play(0.3);
    assert_eq!(w.seen(), Some(1.0));
}

#[test]
fn a_wait_over_before_its_delay_is_never_drawn() {
    for reduced in [false, true] {
        let mut w = Window::new(reduced);
        w.waiting(true);
        assert_eq!(w.play(0.1), 0.0);
        w.waiting(false);
        assert_eq!(w.play(0.6), 0.0, "reduced: {reduced}");
    }
}

#[test]
fn reduce_motion_still_waits_for_a_wait_a_person_started() {
    let mut w = Window::new(true);
    w.rt.update(|d, tx| {
        d.settings_open = true;
        tx.animated();
    });
    assert_eq!(w.play(SHOW_AFTER - 0.02), 0.0);
    w.play(0.5);
    assert_eq!(w.seen(), Some(1.0));
}

/// Rune lands a delayed entrance at once under Reduce Motion when no input
/// caused its commit, so a wait a poll mounted would show at once.
#[test]
fn reduce_motion_still_waits_for_a_wait_the_window_started_itself() {
    let mut w = Window::new(true);
    w.waiting(true);
    assert_eq!(w.play(SHOW_AFTER - 0.02), 0.0, "quiet while short");
    w.play(0.5);
    assert_eq!(w.seen(), Some(1.0), "then shown");
    // Gone and back: it waits again.
    w.waiting(false);
    w.play(0.1);
    w.waiting(true);
    assert_eq!(w.play(SHOW_AFTER - 0.02), 0.0, "quiet again");
    w.play(0.5);
    assert_eq!(w.seen(), Some(1.0));
}

/// A wait is kept only while pending, so nothing piles up behind the ones
/// that showed.
#[test]
fn a_wait_is_kept_only_while_it_is_pending() {
    let mut waits = super::Waits::default();
    waits.begin("a".to_owned(), 1.0);
    assert!(!waits.tend(0.5), "not yet due");
    assert!(waits.pending("a"));
    assert!(waits.tend(1.0), "due: the view runs");
    assert!(!waits.pending("a"));
    assert!(!waits.tend(2.0), "nothing left");
}
