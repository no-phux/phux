// style-literals: illustration
//! The reef: the fleet as an aquarium, each machine a reef with its buoy,
//! every machine's agents it can reach as fish of their harness's species
//! acting out their state. A press on a fish selects it and the camera follows it
//! in; a press on the selected one (or Return) shows its terminal, as the
//! galaxy does. Escape lets go, then closes. Night follows a dark theme.
//!
//! Drawn back to front as the prototype: scenery under the sand's caustics
//! in one canvas, the caustics as a scrolling tile, the rest in another,
//! then labels, the fish's press targets and the readout.

use rune::{Cx, El, canvas, el};

use super::Tokens;
use super::playground::fleet::{self, Body, day_night};
use super::playground::labels::{Label, pill};
use super::playground::pen::Pen;
use crate::desk::Desk;
use crate::reef::{Pal, Reef, TILE};

mod drift;
mod fish;
mod forms;
mod scene;

impl Pen {
    /// Reef's camera with parallax `p` (1 is the scene itself).
    fn set(&mut self, reef: &Reef, p: f32) {
        let z = 1.0 + (reef.cam.z - 1.0) * p;
        self.view(z, reef.to_screen(p)([0.0, 0.0]));
    }
}

pub(super) fn view(desk: &Desk, t: &Tokens, cx: &mut Cx<Desk>) -> El {
    fleet::frame(&desk.reef, t, cx, |root| {
        let r = &desk.reef.scene;
        (art(root, desk, r, t), bodies(r))
    })
}

/// The water, the far ridges, the light and the back kelp, the sand and its
/// caustics, then the reefs, the fish and the drift, and the buoys' labels.
fn art(root: El, desk: &Desk, r: &Reef, t: &Tokens) -> El {
    let pal = r.pal();
    let [water, sand] = still(desk, r);

    let mut back = Pen::new();
    back.set(r, 0.45);
    scene::far(&mut back, r, &pal);
    back.set(r, 1.0);
    scene::rays(&mut back, r);
    scene::sky(&mut back, r, &pal);
    for k in r.kelp.iter().filter(|k| k.back) {
        scene::kelp(&mut back, r, &pal, k, 0.7);
    }

    let mut front = Pen::new();
    front.set(r, 1.0);
    let buoys: Vec<Label> = (r.zones.iter().enumerate())
        .map(|(i, z)| scene::buoy(&mut front, r, z, i))
        .collect();
    for k in r.kelp.iter().filter(|k| !k.back && !k.front) {
        scene::kelp(&mut front, r, &pal, k, 1.0);
    }
    for z in &r.zones {
        scene::reef_back(&mut front, r, &pal, z);
    }
    for z in &r.zones {
        scene::reef_front(&mut front, r, &pal, z);
    }
    drift::sparks(&mut front, r);
    for f in &r.fish {
        fish::fish(&mut front, r, &pal, f);
    }
    drift::bubbles(&mut front, r);
    drift::snow(&mut front, r);
    for k in r.kelp.iter().filter(|k| k.front) {
        scene::kelp(&mut front, r, &pal, k, 1.0);
    }
    drift::vignette(&mut front, r);

    let to = r.to_screen(1.0);
    let full = |e: El| e.absolute(0.0, 0.0).w_full().h_full();
    root.children(water)
        .child(full(canvas(back.into_shape()).key("reef-back")))
        .children(sand)
        .children(caustics(desk, r))
        .child(
            full(canvas(front.into_shape()).key("reef-front"))
                .on_press(Desk::scene_deselect::<Reef>),
        )
        .children(buoys.iter().map(|l| pill(t, l, to(l.at), r.stage.w)))
}

/// The water and the sand, painted once per layout by day and by night and
/// stretched through the camera; dusk blends them.
fn still(desk: &Desk, r: &Reef) -> [Vec<El>; 2] {
    let painted = desk.reef.backdrop.still.get(&r.stage, || {
        let (day, night) = (Pal::at(0.0), Pal::at(1.0));
        let paint = |draw: &dyn Fn(&mut Pen)| {
            let mut pen = Pen::new();
            draw(&mut pen);
            pen.into_shape().view_box(r.stage.w, r.stage.h)
        };
        [
            paint(&|pen| scene::water(pen, r, &day)),
            paint(&|pen| scene::water(pen, r, &night)),
            paint(&|pen| scene::sand(pen, r, &day, 0.0)),
            paint(&|pen| scene::sand(pen, r, &night, 1.0)),
        ]
    });
    let (z, o) = (r.cam.z, r.to_screen(1.0)([0.0, 0.0]));
    let layer = |shape: &rune::Shape, key: String| {
        canvas(shape.clone())
            .key(key)
            .absolute(o[0], o[1])
            .size(r.stage.w * z, r.stage.h * z)
            .cache()
    };
    [("water", 0), ("sand", 2)].map(|(name, at)| {
        day_night(r.stage.nt, |dark| {
            let i = at + usize::from(dark);
            layer(&painted[i], format!("reef-{name}-{i}"))
        })
    })
}

/// Each fish on screen, most of its length across.
fn bodies(r: &Reef) -> Vec<Body<'_>> {
    let to = r.to_screen(1.0);
    (r.fish.iter())
        .map(|f| Body {
            who: &f.who,
            at: to([f.x, f.y]),
            r: f.len(r.s) * 0.75 * r.cam.z,
        })
        .collect()
}

/// The prototype's two scrolling layers of caustic light on the sand, cut
/// at the sand's lowest dip.
fn caustics(desk: &Desk, r: &Reef) -> Vec<El> {
    let to = r.to_screen(1.0);
    let z = r.cam.z;
    let top = to([0.0, r.floor_y + 10.5 * r.s])[1].max(0.0);
    let h = r.stage.h - top;
    if h <= 0.0 {
        return Vec::new();
    }
    let tile = TILE as f32;
    let base = r.floor_y - 12.0 * r.s;
    [(13.0, 6.0, 1.0, 0.3), (-9.0, 10.0, 1.37, 0.2)]
        .into_iter()
        .map(|(vx, vy, scale, alpha): (f32, f32, f32, f32)| {
            let (sx, sy) = (scale * r.s, scale * r.s * 0.42);
            let (tw, th) = (tile * sx * z, tile * sy * z);
            let o = to([
                ((r.stage.t * vx) % tile) * sx,
                base + ((r.stage.t * vy) % tile) * sy,
            ]);
            let (x0, y0) = (o[0].rem_euclid(tw) - tw, (o[1] - top).rem_euclid(th) - th);
            let mut tiles = Vec::new();
            let mut y = y0;
            while y < h {
                let mut x = x0;
                while x < r.stage.w {
                    tiles.push(
                        el().absolute(x, y)
                            .size(tw, th)
                            .pixels(&desk.reef.backdrop.caustic),
                    );
                    x += tw;
                }
                y += th;
            }
            el().absolute(0.0, top)
                .w(r.stage.w)
                .h(h)
                .clip_rounded(0.0)
                .opacity(alpha * (1.0 - r.stage.nt * 0.9))
                .children(tiles)
        })
        .collect()
}
