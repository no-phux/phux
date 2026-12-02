// style-literals: illustration
//! What drifts over the reef: bubbles, marine snow (plankton lit by a
//! passing fish at night), and the vignette over it all.

use crate::playground::Rgb;
use crate::reef::Reef;
use crate::ui::playground::edges::edges;
use crate::ui::playground::pen::Pen;

const WHITE: Rgb = [255.0, 255.0, 255.0];

/// The motes legendary creatures leave behind, under the fish.
pub(super) fn sparks(pen: &mut Pen, r: &Reef) {
    for m in &r.sparks {
        pen.glow([m.x, m.y], 4.0 * r.s, m.c, m.a * 0.7);
    }
}

pub(super) fn bubbles(pen: &mut Pen, r: &Reef) {
    for b in &r.bubbles {
        pen.disc([b.x, b.y], b.r, WHITE, 0.12);
        pen.ring(
            [b.x, b.y],
            b.r,
            r.s,
            [230.0, 250.0, 255.0],
            0.55 - r.stage.nt * 0.15,
        );
        pen.rect(
            b.x - b.r * 0.45,
            b.y - b.r * 0.5,
            b.r * 0.35,
            b.r * 0.35,
            WHITE,
            0.7,
        );
    }
}

pub(super) fn snow(pen: &mut Pen, r: &Reef) {
    let (s, nt) = (r.s, r.stage.nt);
    for p in &r.snow {
        if p.y < r.wave_y(p.x) {
            continue;
        }
        let (c, a) = if nt > 0.05 {
            if p.g > 0.05 {
                pen.glow(
                    [p.x, p.y],
                    (2.0 + p.g * 7.0) * s,
                    [110.0, 240.0, 255.0],
                    nt * p.g * 0.9,
                );
            }
            (
                [150.0, 240.0, 255.0],
                nt * (0.15 + p.r * 0.1) + (1.0 - nt) * (0.18 + p.r * 0.12),
            )
        } else {
            ([240.0, 250.0, 250.0], 0.18 + p.r * 0.12)
        };
        pen.rect(p.x, p.y, p.r * s, p.r * s, c, a);
    }
}

/// The prototype's radial vignette as a darkening in from each edge, in
/// screen points: the corners take two edges, as a radial one darkens them most.
/// Each edge is `N` bands, the outer as dark as `N` stacked ones and each
/// further in one fewer, cut on whole points so no seam shows between them.
pub(super) fn vignette(pen: &mut Pen, r: &Reef) {
    let (w, h) = (r.stage.w, r.stage.h);
    let a = 0.35 + r.stage.nt * 0.25;
    let r0r1 = [w.min(h) * 0.35, w.max(h) * 0.8];
    edges(pen, [w, h], h * 0.475, r0r1, [0.0, 8.0, 16.0], a);
}
