// style-literals: illustration
//! The hive: the fleet as beehives, each machine a comb frame with its
//! stamped plaque, every agent it can reach a bee in its harness's colours
//! acting out its state. A press on a bee selects it and the camera follows
//! it in; a press on the selected one (or Return) shows its terminal, as the
//! galaxy does. Escape lets go, then closes. Night follows a dark theme.
//!
//! Drawn back to front as the prototype: the still backdrop (painted once
//! per layout, day and night) stretched through the camera; flowers, the
//! bees' cells and the comb's light; the plaques; trails, bees, drift and
//! the vignette; then the selection ring, name pills, the bees' press
//! targets and the readout.

use std::f32::consts::TAU;

use rune::{Cx, El, TextStyle, canvas, el, row, text};

use super::Tokens;
use super::playground::edges::edges;
use super::playground::fleet::{self, Body, day_night};
use super::playground::labels;
use super::playground::pen::{Pen, clip_convex, rgba};
use crate::desk::Desk;
use crate::hive::Hive;
use crate::playground::{Pt, Rgb, Scene, mix};

mod bee;
mod comb;
mod scene;

/// A hexagonal cell's outline, point up.
fn hex(c: Pt, r: f32) -> Vec<Pt> {
    (0..6)
        .map(|k| {
            let a = -TAU / 4.0 + k as f32 * TAU / 6.0;
            [c[0] + a.cos() * r, c[1] + a.sin() * r]
        })
        .collect()
}

/// A glow in `n` stacked discs, cut to the convex `clip`. Sixteen sides:
/// Rune fills each fan triangle's box, so a big many-sided disc costs the
/// GPU many times its area, and a faint soft one shows no corners.
fn glow_in(pen: &mut Pen, c: Pt, r: f32, col: Rgb, a: f32, clip: &[Pt], n: usize) {
    if a < 0.01 {
        return;
    }
    for k in 0..n {
        let rk = r * (1.0 - k as f32 / n as f32);
        let disc: Vec<Pt> = (0..16)
            .map(|i| {
                let (s, co) = (i as f32 * TAU / 16.0).sin_cos();
                [c[0] + co * rk, c[1] + s * rk]
            })
            .collect();
        pen.fill(&clip_convex(&disc, clip), col, a * 0.9 / n as f32);
    }
}

/// A horizontal gradient over a rectangle in `n` columns, each reaching a
/// point into the next. `at(k)` is the colour `k` of the way across.
fn hgrad(pen: &mut Pen, x: f32, y: f32, w: f32, h: f32, n: usize, at: impl Fn(f32) -> (Rgb, f32)) {
    let band = w / n as f32;
    for k in 0..n {
        let (c, a) = at((k as f32 + 0.5) / n as f32);
        let bw = if k + 1 == n { band } else { band + 1.0 };
        pen.rect(x + band * k as f32, y, bw, h, c, a);
    }
}

pub(super) fn view(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) -> El {
    fleet::frame(&desk.hive, t, cx, |root| {
        let h = &desk.hive.scene;
        (art(root.clip_rounded(0.0), desk, h, t), bodies(h))
    })
}

/// The backdrop stretched through the camera, the meadow and comb, the
/// plaques, then the bees and the drift over them.
fn art(root: El, desk: &Desk, h: &Hive, t: &Tokens) -> El {
    let (z, o) = h.view();
    let stage = &h.stage;
    let (w, hh) = (stage.w, stage.h);
    let backdrop = {
        let painted = desk
            .hive
            .backdrop
            .get(stage, || (comb::paint(h, false), comb::paint(h, true)));
        let (day, night) = &*painted;
        day_night(stage.nt, |dark| {
            let (shape, key) = if dark {
                (night, "hive-night")
            } else {
                (day, "hive-day")
            };
            canvas(shape.clone())
                .key(key)
                .absolute(o[0], o[1])
                .size(w * z, hh * z)
                .cache()
        })
    };

    let mut mid = Pen::new();
    mid.view(z, o);
    scene::flowers(&mut mid, h);
    scene::home_cells(&mut mid, h);
    scene::light(&mut mid, h);

    let mut front = Pen::new();
    front.view(z, o);
    scene::trails(&mut front, h);
    scene::bees(&mut front, h);
    scene::sleepers(&mut front, h);
    scene::drift(&mut front, h);
    let a = 0.25 + stage.nt * 0.25;
    edges(
        &mut front,
        [w, hh],
        hh / 2.0,
        [w.min(hh) * 0.4, w.max(hh) * 0.8],
        [20.0, 8.0, 0.0],
        a,
    );

    root.children(backdrop)
        .child(
            canvas(mid.into_shape())
                .key("hive-mid")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full(),
        )
        .children((0..h.frames.len()).map(|i| plaque(h, i, t)))
        .child(
            canvas(front.into_shape())
                .key("hive-front")
                .absolute(0.0, 0.0)
                .w_full()
                .h_full()
                .on_press(Desk::scene_deselect::<Hive>),
        )
}

/// Each bee on screen, its body most of its length across.
fn bodies(h: &Hive) -> Vec<Body<'_>> {
    let z = h.cam.z;
    let bee = |b: &'_ crate::hive::Bee| b.len(h.s) * 0.6 * z;
    (h.bees.iter())
        .map(|b| Body {
            who: &b.who,
            at: h.to_screen([b.x, b.y]),
            r: bee(b),
        })
        .collect()
}

/// A frame's stamped plaque on its top bar: the host and how many of its
/// agents need you.
fn plaque(h: &Hive, i: usize, t: &Tokens) -> El {
    let f = &h.frames[i];
    let (z, nt) = (h.cam.z, h.stage.nt);
    let at = h.to_screen([f.x + f.w / 2.0, f.y + f.bar / 2.0]);
    let bh = (f.bar - 6.0).min(22.0) * z;
    let size = (10.0 + 2.0 * h.s).round() * z;
    let ink = rgba([70.0, 34.0, 8.0], 0.9);
    let wood = rgba(mix([238.0, 206.0, 156.0], [120.0, 92.0, 60.0], nt), 1.0);
    let nail = || {
        el().size(2.6 * z, 2.6 * z)
            .radius(1.3 * z)
            .fill(rgba([70.0, 34.0, 8.0], 0.6))
    };
    let w8 = h.census(i).1;
    let pulse = 1.0 + 0.08 * (h.stage.t * 5.0).sin();
    let badge = (w8 > 0).then(|| {
        let (fill, ink) = labels::count_colors(t);
        let d = bh - 4.0 * z;
        el().size(d, d)
            .radius(d / 2.0)
            .center()
            .scale(pulse)
            .fill(fill)
            .child(
                text(w8.to_string())
                    .font(TextStyle::new(size, 600.0))
                    .color(ink),
            )
    });
    row()
        .absolute(at[0] - 300.0, at[1] - bh / 2.0)
        .w(600.0)
        .justify_center()
        .child(
            row()
                .h(bh)
                .px(3.0 * z)
                .gap(5.0 * z)
                .radius(3.0 * z)
                .items_center()
                .fill(wood)
                .border(1.0, rgba([80.0, 40.0, 10.0], 0.55))
                .child(nail())
                .child(crate::host_color::dot(&f.host, 7.0 * z, wood))
                .child(
                    text(f.host.to_uppercase())
                        .font(TextStyle::new(size, 600.0))
                        .color(ink),
                )
                .children(badge)
                .child(nail()),
        )
}
