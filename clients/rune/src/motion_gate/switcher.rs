//! The phone's session switcher, as a thumb drives it and the server
//! answers it: opening on the live grid of the session on screen, paging
//! by an arrow and by a swipe to a session whose picture arrives a beat
//! later, and back and forth between sessions already seen. Nothing may
//! flash a loading state, swap words in place or jump: a card and its
//! caption page in together, its name crossfades, and a picture that
//! arrives fades in where the card was empty.

use rune::TouchPhase::{Ended, Moved, Started};
use rune::motion_gate::{AllowRow, Job, Recording};

use super::{Stage, cell};
use crate::desk::phone::previews::Picture;

/// What a read of another session's screen shows when it comes back.
const API: &[&str] = &[
    "\x20 Compiling api v0.4.1",
    "\x20  Finished `dev` profile in 3.2s",
    "\x20  Running target/debug/api",
    "listening on 0.0.0.0:8080",
    "$ ",
];

pub(super) fn cells() -> Vec<(String, Job)> {
    vec![
        cell("phone/switcher-open", open),
        cell("phone/switcher-step", step),
        cell("phone/switcher-swipe", swipe),
        cell("phone/switcher-back-and-forth", back_and_forth),
    ]
}

/// These cells open the switcher as `phone/switcher-tap` does, so each
/// gets that cell's rows, scoped to itself and capped at what it shows,
/// ahead of the shared `phone/` rows so it spends none of their caps.
pub(super) fn allow() -> Vec<AllowRow> {
    const HOLDER: &str = "the switcher's holder arrives as nothing and leaves its \
         entrance to the page in it (`ui/phone/motion.rs`, `holding`)";
    const DOCK: &str = "the background's dock hands over to the switcher's copy of \
         it, standing where it does, in one frame (`ui/phone.rs`, `dock`)";
    let mut rows = Vec::new();
    for (name, docks) in [
        ("phone/switcher-open", 0),
        ("phone/switcher-step", 0),
        ("phone/switcher-swipe", 0),
        ("phone/switcher-back-and-forth", 1),
    ] {
        rows.push(AllowRow::new("pop-in", "phone-switcher-layer-modal", name, HOLDER).max(1));
        if docks > 0 {
            rows.push(AllowRow::new("fade-snap", "phone/phone-dock", name, DOCK).max(docks));
        }
    }
    rows
}

impl Stage {
    /// A finger taps the element keyed `key`, held 50 ms, then `secs` play.
    fn tap_switcher(&mut self, key: &str, secs: f64) -> &mut Self {
        let (x, y) = self.run.rt.find(key).unwrap_or_else(|| panic!("no {key}"));
        for (phase, what) in [(Started, "tap"), (Ended, "lift")] {
            self.act(&format!("{what} {key}"), |rt| {
                let at = rt.clock;
                crate::mobile::touch(rt, 1, phase, x, y, at);
            });
            self.play(0.05);
        }
        self.play(secs);
        self
    }

    /// The server answers the previewed session's read, then `secs` play.
    fn answers(&mut self, secs: f64) -> &mut Self {
        self.arrive(|d| d.answer_switcher_read(API), secs)
    }

    /// Where the card is drawn across the screen.
    fn card_x(&self) -> f32 {
        let (rect, _) = self
            .run
            .rt
            .presented("phone-switcher-card")
            .expect("a card");
        rect[0]
    }

    /// The card never says it is loading, nor shows a stale one.
    fn never_loading(&self) {
        assert!(
            self.run.rt.find("phone-switcher-loading").is_none(),
            "a loading caption over a session seen before"
        );
    }
}

/// The switcher opens on where you are: its live grid on the card from
/// the first frame (seen at 20 ms and 250 ms in the film), no read.
fn open() -> Recording {
    let mut s = Stage::phone(false);
    s.tap_switcher("phone-place", 0.02);
    assert!(matches!(
        s.run.rt.state.switcher_picture(),
        Picture::Shown { live: true, .. }
    ));
    s.never_loading();
    s.play(0.23);
    s.never_loading();
    s.play(0.6);
    s.done()
}

/// The next session's card pages in from the right by its arrow, its
/// name crossfading in the pill; its picture lands a beat later, faster
/// than a loading caption would show, and fades in.
fn step() -> Recording {
    let mut s = Stage::phone(false);
    s.tap_switcher("phone-place", 0.8);
    let rest = s.card_x();
    s.tap_switcher("phone-switcher-next", 0.0);
    // Seen on its way in from the right, not landed whole in one frame.
    let x = s.card_x();
    assert!(x > rest + 40.0, "the card pages in: {x} from {rest}");
    s.play(0.05);
    s.answers(0.8);
    assert!((s.card_x() - rest).abs() < 0.5, "and settles");
    s.never_loading();
    s.done()
}

/// The card is swiped to the next session and let go past a third: the
/// next card carries on at the finger's speed; its picture arrives.
fn swipe() -> Recording {
    let mut s = Stage::phone(false);
    s.tap_switcher("phone-place", 0.8);
    let (x, y) = s.run.rt.find("phone-switcher-card").expect("a card");
    s.act("finger down", |rt| {
        let at = rt.clock;
        crate::mobile::touch(rt, 2, Started, x, y, at);
    });
    let n = 24u8;
    for k in 1..=n {
        let t = f32::from(k) / f32::from(n);
        let eased = t * t * (3.0 - 2.0 * t);
        s.act("finger moves", |rt| {
            let at = rt.clock;
            crate::mobile::touch(rt, 2, Moved, x - 180.0 * eased, y, at);
        });
    }
    s.act("finger lifts", |rt| {
        let at = rt.clock;
        crate::mobile::touch(rt, 2, Ended, x - 180.0, y, at);
    });
    s.play(0.08);
    s.answers(0.8);
    s.done()
}

/// To a session and back and to it again: the way back is the live grid,
/// and the way on again is its kept picture at once, never loading.
fn back_and_forth() -> Recording {
    let mut s = Stage::phone(false);
    s.tap_switcher("phone-place", 0.8);
    s.tap_switcher("phone-switcher-next", 0.1);
    s.answers(0.7);
    s.tap_switcher("phone-switcher-prev", 0.7);
    s.never_loading();
    s.tap_switcher("phone-switcher-next", 0.0);
    s.never_loading();
    assert!(matches!(
        s.run.rt.state.switcher_picture(),
        Picture::Shown { live: false, .. }
    ));
    s.play(0.8);
    s.never_loading();
    s.done()
}
