//! The motion gate: the app's window, driven headless on the virtual
//! clock as a person and a server drive it, every frame recorded and read
//! by Rune's motion checker for what a person would see go wrong (a pop, a
//! jump, a flicker, a snap of colour, a spring that overshoots or never
//! settles). See `rune::motion_gate::RULES`.
//!
//! A cell is one scenario: [`Stage`] builds the populated window, a press
//! ([`Stage::press`]) is a person's input and moves on the spring its
//! change asks for, and [`Stage::arrive`] is the server's news, which
//! moves only where `poll` asks for motion. `just rune-motion` runs every
//! cell, or those matching a filter, and prints each finding; `just
//! rune-motion-sheet 'cell|frame'` paints a contact strip around a frame.
//!
//! A finding that is the design goes in its surface's `allow`, with why.

use rune::Env;
use rune::motion_gate::{self, Job, Recording, Run};

use crate::desk::Desk;
use crate::keys::Shortcut;
use crate::test_support::live;
use crate::test_support::scene::Scene;

mod chrome;
mod film;
mod overlays;
mod panes;
mod sidebar;
mod tabs;

/// Frames a second the gate records at: a 120 Hz display's.
const HZ: f64 = 120.0;
/// The window, in points.
const SIZE: (f32, f32) = crate::test_support::GALLERY;

/// One cell being recorded.
pub(super) struct Stage {
    pub run: Run<Desk>,
    film: Option<film::Film>,
}

impl Stage {
    /// The populated window at rest, split when `split`; the next frame
    /// recorded is the settled start.
    pub(super) fn new(split: bool) -> Self {
        Self::with(split, |_| {})
    }

    /// [`Stage::new`], with `setup` applied to the desk before it shows.
    pub(super) fn with(split: bool, setup: impl FnOnce(&mut Desk)) -> Self {
        let scene = Scene::new(str::to_owned, split);
        let mut desk = scene.desk;
        setup(&mut desk);
        let mut rt = live::live(desk, SIZE, Env::new(true, crate::test_support::SCALE));
        rt.update(Scene::arrive(scene.topology, scene.agents));
        let mut run = Run::new(rt, HZ);
        // A new connection's picture settles for a second (`arrivals`).
        run.idle(1.5);
        let film = film::Film::start(&mut run);
        run.step();
        Self { run, film }
    }

    /// A person presses `action`'s chord, then `secs` play.
    pub(super) fn press(&mut self, action: Shortcut, secs: f64) -> &mut Self {
        self.run
            .act(&format!("{action:?}"), |rt| live::press(rt, action));
        self.run.play(secs);
        self
    }

    /// The server's news: `change` lands as `poll` applies it, asking for
    /// motion as `poll` does, then `secs` play.
    pub(super) fn arrive(&mut self, change: impl FnOnce(&mut Desk), secs: f64) -> &mut Self {
        self.run.rt.update(move |d, tx| {
            change(d);
            d.animate_arrivals(true, false, tx);
        });
        self.run.play(secs);
        self
    }

    pub(super) fn done(self) -> Recording {
        if let Some(film) = self.film {
            film.wrap();
        }
        self.run.rec
    }
}

/// A cell named `name` playing `scenario`.
pub(super) fn cell(name: &str, scenario: fn() -> Recording) -> (String, Job) {
    let named = name.to_owned();
    let job = move || {
        film::recording(&named);
        scenario()
    };
    (name.to_owned(), Box::new(job))
}

#[test]
fn motion_gate() {
    let cells: Vec<_> = [
        chrome::cells(),
        overlays::cells(),
        panes::cells(),
        sidebar::cells(),
        tabs::cells(),
    ]
        .into_iter()
        .flatten()
        .collect();
    let allow: Vec<_> = [
        chrome::allow(),
        overlays::allow(),
        panes::allow(),
        sidebar::allow(),
        tabs::allow(),
    ]
        .into_iter()
        .flatten()
        .collect();
    motion_gate::gate_rows(cells, &allow);
}
