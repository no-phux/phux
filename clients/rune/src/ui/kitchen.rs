// style-literals: illustration
//! The kitchen: the fleet as a restaurant, each machine a line with its
//! sign, every agent it can reach a chef in its harness's colours acting out
//! its state. A press on a chef selects it; a press on the selected one (or
//! Return) shows its terminal, as the galaxy does. Escape lets go, then
//! closes. Night follows a dark theme: the lights go down to warm pools.
//!
//! Drawn back to front as the prototype: the room once per layout in one
//! canvas, the stations, pass, chefs, air and night in another, then the
//! line signs, the neon, name pills, the chefs' press targets and the readout.

use crate::num;
use rune::{Cx, El, TextStyle, canvas, el, row, text};

use super::Tokens;
use super::playground::fleet::{self, Body};
use super::playground::labels;
use super::playground::pen::{Pen, rgba};
use crate::desk::Desk;
use crate::kitchen::{Goal, Kitchen, PartKind};
use crate::playground::{Mood, Pt, Scene};

mod chef;
mod room;

use chef::{AMBER, MINT, pool};

/// The night's darkness is worked out on a grid this many points across.
const CELL: f32 = 4.0;

pub(super) fn view(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) -> El {
    fleet::frame(&desk.kitchen, t, cx, |root| {
        let k = &desk.kitchen.scene;
        (art(root, desk, k, t), bodies(k))
    })
}

/// The room, the chefs and the air, the night over them, then what shines
/// through it, the signs and the neon.
fn art(root: El, desk: &Desk, k: &Kitchen, t: &Tokens) -> El {
    let backdrop = &desk.kitchen.backdrop;
    let walls = backdrop.room.get(&k.stage, || room::room(k)).clone();
    let mut pen = Pen::new();
    scene(&mut pen, k);
    let mut over = Pen::new();
    glows(&mut over, k);
    let dark = (k.stage.nt > 0.02).then(|| {
        let (w, h, rgba) = night(k);
        backdrop.mask.set(w, h, rgba);
        el().absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .pixels(&backdrop.mask)
    });
    root.child(
        canvas(walls)
            .key("kitchen-room")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full(),
    )
    .child(
        canvas(pen.into_shape())
            .key("kitchen-front")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full()
            .on_press(Desk::scene_deselect::<Kitchen>),
    )
    .children(dark)
    .child(
        canvas(over.into_shape())
            .key("kitchen-over")
            .absolute(0.0, 0.0)
            .w_full()
            .h_full(),
    )
    .children(
        k.lines
            .iter()
            .enumerate()
            .map(|(i, l)| sign(k, i, [l.x0 + 2.0, l.y0], t)),
    )
    .child(neon(k))
}

/// Each chef on screen, found by its upper body.
fn bodies(k: &Kitchen) -> Vec<Body<'_>> {
    (k.chefs.iter())
        .map(|c| {
            let (at, r) = k.hit(c);
            Body { who: &c.who, at, r }
        })
        .collect()
}

/// Everything that moves, in the prototype's order.
fn scene(pen: &mut Pen, k: &Kitchen) {
    let (t, cs) = (k.stage.t, k.cs);
    for c in k
        .chefs
        .iter()
        .filter(|c| c.arrived() && c.who.mood == Mood::Working)
    {
        if let Goal::Station(s) = c.goal {
            chef::prop(pen, k, k.line_of(c), c, s);
        }
    }
    for (i, l) in k.lines.iter().enumerate() {
        chef::pass(pen, k, l, i);
    }
    let pulse = 0.6 + 0.4 * (t * 5.0).sin();
    for c in k.chefs.iter().filter(|c| c.who.mood == Mood::Waiting) {
        pool(pen, [c.x, c.y], 26.0 * cs, 11.0 * cs, AMBER, 0.5 * pulse);
    }
    let mut order: Vec<_> = k.chefs.iter().collect();
    order.sort_by(|a, b| a.y.total_cmp(&b.y));
    for c in order {
        chef::chef(pen, k, c);
    }
    chef::parts(pen, &k.parts);
}

/// What shines over the dark: warm lamp pools, the bells' glow and the
/// neon's halo.
fn glows(pen: &mut Pen, k: &Kitchen) {
    let (cs, nt) = (k.cs, k.stage.nt);
    if nt > 0.02 {
        for l in &k.lines {
            for &lamp in &l.lamps {
                pen.glow(lamp, 90.0 * cs, [255.0, 170.0, 80.0], 0.16 * nt);
            }
        }
        for c in k.chefs.iter().filter(|c| c.who.mood == Mood::Waiting) {
            pen.glow([c.x, c.y - 16.0], 40.0 * cs, AMBER, 0.3 * nt);
        }
    }
    let on = neon_on(k);
    pen.glow(k.neon, 40.0, [255.0, 70.0, 120.0], 0.45 * on);
}

/// How lit the neon is: dim by day, flickering now and then.
fn neon_on(k: &Kitchen) -> f32 {
    let flicker = (k.stage.t * 31.0).sin() > 0.96 && (k.stage.t * 7.0).sin() > 0.0;
    (0.25 + 0.75 * k.stage.nt) * if flicker { 0.35 } else { 1.0 }
}

/// The dark, with clear pools where the lamps, the pass and the chefs are,
/// as the prototype's mask canvas: each light takes off its share of what's
/// left. A small image the GPU stretches smooth: width, height, RGBA.
fn night(k: &Kitchen) -> (u32, u32, Vec<u8>) {
    let cs = k.cs;
    let mut lit: Vec<(Pt, f32, f32)> = Vec::new();
    for l in &k.lines {
        lit.extend(l.lamps.iter().map(|&at| (at, 95.0 * cs, 0.85)));
        lit.push((
            [(l.x0 + l.brk + l.x1) / 2.0, l.py0 + 8.0],
            (l.x1 - l.x0 - l.brk) * 0.55,
            0.75,
        ));
        lit.push(([l.x0 + l.brk * 0.4, l.y1 - 20.0], 50.0 * cs, 0.35));
    }
    for c in &k.chefs {
        match c.who.mood {
            Mood::Waiting => lit.push(([c.x, c.y - 14.0], 48.0 * cs, 0.95)),
            Mood::Done => lit.push(([c.x, c.y], 34.0 * cs, 0.7)),
            Mood::Working if c.arrived() => {
                if let Goal::Station(s) = c.goal {
                    let st = &k.line_of(c).work[s];
                    if st.kind == 0 || st.kind == 2 {
                        lit.push(([st.x, st.iy], 34.0 * cs, 0.8));
                    }
                }
            }
            _ => {}
        }
    }
    lit.extend(
        k.parts
            .iter()
            .filter(|p| p.kind == PartKind::Flame)
            .map(|p| ([p.x, p.y], p.r * 4.0, 0.5)),
    );
    lit.push((k.neon, 70.0, 0.8));
    let (cols, rows) = (
        num::sat_u32((k.stage.w / CELL).ceil()),
        num::sat_u32((k.stage.h / CELL).ceil()),
    );
    let (nx, ny) = (cols as usize, rows as usize);
    let mut left = vec![1.0f32; nx * ny];
    for (at, r, a) in lit {
        let (i0, i1) = (
            num::sat_usize(((at[0] - r) / CELL).floor().max(0.0)),
            num::sat_usize(((at[0] + r) / CELL).ceil()).min(nx),
        );
        let (j0, j1) = (
            num::sat_usize(((at[1] - r) / CELL).floor().max(0.0)),
            num::sat_usize(((at[1] + r) / CELL).ceil()).min(ny),
        );
        for j in j0..j1 {
            for i in i0..i1 {
                let d = ((i as f32 + 0.5) * CELL - at[0]).hypot((j as f32 + 0.5) * CELL - at[1]);
                if d < r {
                    left[j * nx + i] *= 1.0 - a * (1.0 - d / r);
                }
            }
        }
    }
    let dark = 0.78 * k.stage.nt;
    let rgba = left
        .iter()
        .flat_map(|v| [8, 8, 24, num::sat_u8((v * dark * 255.0).round())])
        .collect();
    (cols, rows, rgba)
}

/// A line's sign: its machine, a lamp, and how many there need you.
fn sign(k: &Kitchen, i: usize, [x, y]: Pt, t: &Tokens) -> El {
    let l = &k.lines[i];
    let waiting = k.census(i).1;
    let lamp = if l.known {
        rgba(MINT, 0.8)
    } else {
        rgba([150.0, 156.0, 160.0], 0.6)
    };
    el().absolute(x - 2.0, y - 2.0)
        .px(2.0)
        .py(2.0)
        .radius(4.0)
        .fill(rgba([122.0, 84.0, 52.0], 1.0))
        .child(
            row()
                .h(19.0)
                .px(8.0)
                .gap(6.0)
                .radius(3.0)
                .items_center()
                .fill(rgba([38.0, 48.0, 44.0], 1.0))
                .child(crate::host_color::dot(
                    &l.host,
                    7.0,
                    rgba([38.0, 48.0, 44.0], 1.0),
                ))
                .child(
                    text(l.host.to_uppercase())
                        .font(TextStyle::new(10.5, 600.0))
                        .color(rgba([242.0, 239.0, 228.0], 1.0)),
                )
                .child(el().size(5.0, 5.0).radius(2.5).fill(lamp))
                .children((waiting > 0).then(|| labels::count(t, waiting, 15.0))),
        )
}

/// The OPEN sign on the back wall, brighter at night.
fn neon(k: &Kitchen) -> El {
    let on = neon_on(k);
    let ink = [255.0, 130.0 + 90.0 * on, 170.0 + 60.0 * on];
    let [x, y] = k.neon;
    el().absolute(x - 34.0, y - 13.0)
        .size(68.0, 26.0)
        .center()
        .child(
            text("OPEN")
                .font(TextStyle::new(18.0, 800.0))
                .color(rgba(ink, 0.45 + 0.55 * on)),
        )
}
