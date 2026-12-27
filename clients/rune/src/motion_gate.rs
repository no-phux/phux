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

use phux_protocol::ids::ResourceId;
use rune::Env;
use rune::motion_gate::{self, Job, Recording, Run};

use crate::desk::Desk;
use crate::test_support::arranged;
use crate::test_support::live;
use crate::test_support::scene::Scene;
use phux_client_core::layout::{ArrangementDoc, Group, LayoutNode, LayoutState, SplitDir};
use phux_client_runtime::control::{Event, Topology};
use phux_config_core::rune::MotionStyle;

mod film;
mod phone;
mod phone_switch;
mod snappy;
mod switcher;
mod times;

/// Frames a second the gate records at: a 120 Hz display's.
const HZ: f64 = 120.0;

/// One cell being recorded.
pub(super) struct Stage {
    pub run: Run<Desk>,
    film: Option<film::Film>,
    /// Each frame's own CPU time, unless a film is drawing (`times`).
    meter: Option<times::Meter>,
}

impl Stage {
    /// [`Stage::with`] in a `size` point window.
    pub(super) fn sized(split: bool, size: (f32, f32), setup: impl FnOnce(&mut Desk)) -> Self {
        Self::shown(split, "", size, setup)
    }

    fn shown(split: bool, output: &str, size: (f32, f32), setup: impl FnOnce(&mut Desk)) -> Self {
        let mut scene = Scene::new(str::to_owned, split);
        if !output.is_empty() {
            scene.replica.feed(output);
        }
        let mut desk = scene.desk;
        setup(&mut desk);
        Self::start(desk, size, scene.topology, scene.agents, false)
    }

    /// [`Stage::arranged`] in a `size` point window, `setup` applied to
    /// the desk before it shows.
    pub(super) fn arranged_in(
        doc: &ArrangementDoc,
        size: (f32, f32),
        setup: impl FnOnce(&mut Desk),
    ) -> Self {
        let mut scene = Scene::organized(str::to_owned, true);
        arranged::arrange(&scene.replica.client, 3, doc);
        setup(&mut scene.desk);
        Self::start(scene.desk, size, scene.topology, scene.agents, true)
    }

    fn start(
        mut desk: Desk,
        size: (f32, f32),
        topology: Topology,
        agents: Vec<Event>,
        relayout: bool,
    ) -> Self {
        desk.settings.motion = style();
        let mut rt = window(desk, size);
        rt.update(Scene::arrive(topology, agents));
        if relayout {
            rt.update(|d, _| d.relayout());
        }
        let mut run = Run::new(rt, HZ);
        // A new connection's picture settles for a second (`arrivals`).
        run.idle(1.5);
        let film = film::Film::start(&mut run);
        let meter = film.is_none().then(|| times::Meter::start(&mut run));
        let mut stage = Self { run, film, meter };
        stage.step();
        stage
    }

    /// Records one frame, timing its own work.
    pub(super) fn step(&mut self) {
        if let Some(meter) = &self.meter {
            meter.mark();
        }
        self.run.step();
    }

    /// Records `secs` of frames.
    pub(super) fn play(&mut self, secs: f64) {
        for _ in 0..crate::num::sat_usize((secs / self.run.dt).round()) {
            self.step();
        }
    }

    /// An input on the next frame: `f` runs, then the frame it lands on
    /// is recorded, as `Run::act` records it.
    pub(super) fn act(&mut self, what: &str, f: impl FnOnce(&mut rune::Runtime<Desk>)) {
        self.run.rec.input(what);
        f(&mut self.run.rt);
        self.step();
    }

    /// The server's news: `change` lands as `poll` applies it, asking for
    /// motion as `poll` does, then `secs` play.
    pub(super) fn arrive(&mut self, change: impl FnOnce(&mut Desk), secs: f64) -> &mut Self {
        self.run.rt.update(move |d, tx| {
            change(d);
            d.animate_arrivals(true, false, tx);
        });
        self.play(secs);
        self
    }

    pub(super) fn done(mut self) -> Recording {
        if let Some(film) = self.film {
            film.wrap();
        }
        if let Some(meter) = &self.meter {
            meter.apply(&mut self.run.rec);
        }
        self.run.rec
    }
}

/// The animation style every cell's window moves with: `MOTION_GATE_STYLE`
/// (`natural`, `snappy` or `off`, as `[rune] motion` spells them), else
/// the house's. `just rune-motion` runs Natural; Snappy's quicker springs
/// must settle as cleanly.
fn style() -> MotionStyle {
    let named = std::env::var("MOTION_GATE_STYLE").unwrap_or_default();
    match named.trim() {
        "" | "natural" => MotionStyle::Natural,
        "snappy" => MotionStyle::Snappy,
        "off" => MotionStyle::Off,
        other => panic!("MOTION_GATE_STYLE={other:?}: natural, snappy or off"),
    }
}

/// `desk` in a live window.
pub(super) fn window(desk: Desk, size: (f32, f32)) -> rune::Runtime<Desk> {
    live::live(desk, size, Env::new(true, crate::test_support::SCALE))
}

/// An arrangement of one tab per tree, each named and identified by its
/// place, `active` the one shown.
pub(super) fn tabs_of(trees: &[LayoutNode], active: usize) -> ArrangementDoc {
    let groups = (trees.iter().zip(1u8..))
        .map(|(tree, n)| {
            let state = LayoutState {
                tree: Some(tree.clone()),
                ..LayoutState::default()
            };
            Group::with_id([n; 16], n.to_string(), state)
        })
        .collect();
    ArrangementDoc {
        active,
        ..ArrangementDoc::from_groups(groups)
    }
}

pub(super) fn two(ratio: f32) -> LayoutNode {
    LayoutNode::Split {
        dir: SplitDir::Horizontal,
        ratio,
        left: Box::new(LayoutNode::Leaf(ResourceId::local(1))),
        right: Box::new(LayoutNode::Leaf(ResourceId::local(2))),
    }
}

/// A cell named `name` playing `scenario`.
pub(super) fn cell(name: &str, scenario: fn() -> Recording) -> (String, Job) {
    let named = name.to_owned();
    let job = move || {
        film::recording(&named);
        times::timed(&named, scenario)
    };
    (name.to_owned(), Box::new(job))
}

#[test]
fn motion_gate() {
    let cells: Vec<_> = [phone::cells(), phone_switch::cells(), switcher::cells()]
        .into_iter()
        .flatten()
        .collect();
    let snappy = if style() == MotionStyle::Snappy {
        snappy::allow()
    } else {
        Vec::new()
    };
    let allow: Vec<_> = [
        snappy,
        switcher::allow(),
        // Ahead of the phone's own, which would take the switch cells' rows
        // past their caps.
        phone_switch::allow(),
        phone::allow(),
    ]
    .into_iter()
    .flatten()
    .collect();
    motion_gate::gate_rows(cells, &allow);
    times::verdict();
}
