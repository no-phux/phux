// style-literals: illustration
//! The pit lane: the fleet as a race circuit, each machine a team garage on
//! the pit lane, every machine's agents it can reach as race cars in their
//! harness's livery acting out their state. A press on a car selects it; a
//! press on the selected one (or Return) shows its terminal, as the galaxy
//! does. Escape lets go, then closes. Night follows a dark theme.
//!
//! Drawn back to front as the prototype: the grounds, drawn once per layout
//! by day and by night (night faded in over day), the cars and the sky in
//! one canvas, then the garages' boards, name pills, the cars' press targets
//! and the readout. The camera stays put: a car laps too fast to follow.

use rune::{Cx, El, canvas, row, text};

use super::Tokens;
use super::playground::fleet::{self, Body, day_night};
use super::playground::labels;
use super::playground::pen::{Pen, rgba};
use crate::desk::Desk;
use crate::pitlane::{AMBER, Mode, PitLane};
use crate::playground::{Mood, Scene};

mod car;
mod ground;

const BOARD_H: f32 = 19.0;

pub(super) fn view(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) -> El {
    fleet::frame(&desk.pitlane, t, cx, |root| {
        let r = &desk.pitlane.scene;
        (art(root, desk, r, t), bodies(r))
    })
}

/// The grounds, the cars and the sky over them, then the garages' boards.
fn art(root: El, desk: &Desk, r: &PitLane, t: &Tokens) -> El {
    let mut pen = Pen::new();
    for c in &placed(r) {
        car::car(&mut pen, r, c);
        if c.landed && c.who.mood == Mood::Waiting {
            let team = r.garages.get(r.host_of(c)).map_or(AMBER, |g| g.c);
            car::crew(&mut pen, r, c, team);
        }
        if c.landed && c.who.mood == Mood::Done {
            car::flag(&mut pen, r, c);
        }
    }
    car::sky(&mut pen, r);

    let full =
        |shape: rune::Shape, key: &str| canvas(shape).key(key).absolute(0.0, 0.0).w_full().h_full();
    let grounds = {
        let painted = desk.pitlane.backdrop.get(&r.stage, || {
            (ground::paint(r, false), ground::paint(r, true))
        });
        let (day, night) = &*painted;
        day_night(r.stage.nt, |dark| {
            if dark {
                full(night.clone(), "pitlane-night")
            } else {
                full(day.clone(), "pitlane-day")
            }
        })
    };
    root.children(grounds)
        .child(full(pen.into_shape(), "pitlane-cars").on_press(Desk::scene_deselect::<PitLane>))
        .children(r.garages.iter().enumerate().map(|(i, _)| board(r, i, t)))
}

/// The cars on the circuit, those in the pit lane under those racing past.
fn placed(r: &PitLane) -> Vec<&crate::pitlane::Car> {
    let mut order: Vec<_> = r.cars.iter().filter(|c| c.placed).collect();
    order.sort_by_key(|c| c.mode == Mode::Track);
    order
}

/// Each car on the circuit, on screen.
fn bodies(r: &PitLane) -> Vec<Body<'_>> {
    (placed(r).into_iter())
        .map(|c| Body {
            who: &c.who,
            at: [c.x, c.y],
            r: c.r(r.k),
        })
        .collect()
}

/// A garage's board under it: the machine's name in its team colour, in
/// whichever ink reads on it, and the count of its agents that need you.
fn board(r: &PitLane, i: usize, t: &Tokens) -> El {
    let g = &r.garages[i];
    let waiting = r.census(i).1;
    let at = r.to_s(
        f32::midpoint(g.u0, g.u1),
        0.43 + if r.portrait { 0.07 } else { 0.035 },
    );
    let ink = crate::theme::on_fill(rgba(g.c, 1.0));
    row()
        .absolute(at[0] - 160.0, at[1] - BOARD_H / 2.0)
        .w(320.0)
        .justify_center()
        .child(
            row()
                .h(BOARD_H)
                .px(9.0)
                .gap(6.0)
                .radius(4.0)
                .items_center()
                .fill(rgba(g.c, 1.0))
                .child(text(g.host.to_uppercase()).font(t.ty.caption).color(ink))
                .children((waiting > 0).then(|| labels::count(t, waiting, 15.0))),
        )
}
