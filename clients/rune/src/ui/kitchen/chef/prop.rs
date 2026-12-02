// style-literals: illustration
//! What's on a working station, prototype `prop`: the stove's burner and
//! pan, the board's chopping, the wok's toss.

use std::f32::consts::{PI, TAU};

use super::super::room::{WHITE, hex};
use crate::kitchen::{Chef, Kitchen, Line};
use crate::ui::playground::pen::Pen;

/// A station's centre and size, and the chef's clock there.
#[derive(Clone, Copy)]
struct Spot {
    x: f32,
    y: f32,
    r: f32,
    t: f32,
    ph: f32,
    cs: f32,
}

/// What's on a working station, prototype `prop`.
pub(in crate::ui::kitchen) fn prop(pen: &mut Pen, kt: &Kitchen, l: &Line, c: &Chef, s: usize) {
    let st = &l.work[s];
    let (t, cs, ph) = (kt.stage.t, kt.cs, c.ph);
    let (x, y, r) = (st.x, st.iy, 10.0 * cs);
    let at = Spot { x, y, r, t, ph, cs };
    match st.kind {
        0 => stove(pen, at, c.seed % 2 == 1),
        1 | 3 => board(pen, at, st.kind == 1, c.seed),
        _ => wok(pen, at),
    }
}

/// A ring of flame under a pan of sauce, stirred.
fn stove(pen: &mut Pen, at: Spot, odd: bool) {
    let Spot { x, y, r, t, ph, cs } = at;
    for k in 0..8 {
        let an = k as f32 / 8.0 * TAU + t * 0.6;
        let fl = 2.6 + (t * 19.0 + k as f32 * 2.3).sin() * 1.2;
        let (col, a) = if k % 2 == 1 {
            ([90.0, 160.0, 255.0], 0.85)
        } else {
            ([255.0, 150.0, 40.0], 0.9)
        };
        pen.disc(
            [x + an.cos() * r * 1.02, y + an.sin() * r * 1.02],
            fl * cs * 0.6,
            col,
            a,
        );
    }
    pen.disc([x, y], r * 0.95, hex(0x004a_5057), 1.0);
    pen.disc([x, y], r * 0.82, hex(0x00c2_c8cd), 1.0);
    pen.disc(
        [x, y],
        r * 0.66,
        if odd {
            hex(0x00c7_672f)
        } else {
            hex(0x00d9_a441)
        },
        1.0,
    );
    let an = t * 4.0 + ph;
    pen.line(
        [x + an.cos() * r * 0.4, y + an.sin() * r * 0.4],
        [x + r * 0.6 + 6.0, y + r * 0.9 + 6.0],
        1.6,
        hex(0x00e8_ecef),
        1.0,
    );
}

/// Vegetables being chopped (`veg`), or a plate being dressed, and the knife.
fn board(pen: &mut Pen, at: Spot, veg: bool, seed: u32) {
    const VEG: [u32; 5] = [
        0x005f_ae4a,
        0x00e2_533f,
        0x00f2_c14e,
        0x007c_c35a,
        0x00e8_e2c8,
    ];
    let Spot { x, y, r, t, ph, .. } = at;
    let chop = (t * 11.0 + ph).sin().abs();
    if veg {
        for k in 0..5 {
            let c = hex(VEG[(k + seed as usize) % 5]);
            pen.rect(
                x - r * 0.9 + k as f32 * 3.3,
                y - 2.0 + (k % 2) as f32 * 3.0,
                3.0,
                3.0,
                c,
                1.0,
            );
        }
    } else {
        pen.disc([x, y], r * 0.75, WHITE, 1.0);
        pen.disc([x - 2.0, y - 1.0], 3.0, hex(0x007c_c35a), 1.0);
        pen.disc([x + 2.0, y + 1.0], 2.5, hex(0x00e2_533f), 1.0);
    }
    pen.line(
        [x + r * 0.2, y - chop * 4.0],
        [x + r * 1.1, y - 2.0 - chop * 6.0],
        2.0,
        hex(0x00ee_f2f5),
        1.0,
    );
}

/// A wok over its flames, tossing its food now and then.
fn wok(pen: &mut Pen, at: Spot) {
    const FOOD: [u32; 4] = [0x00e9_b44c, 0x00d4_582e, 0x008f_c35a, 0x00f1_d79a];
    let Spot { x, y, r, t, ph, cs } = at;
    let toss = ((t + ph) % 2.4) / 2.4;
    let up = if toss < 0.25 {
        (toss / 0.25 * PI).sin()
    } else {
        0.0
    };
    for k in 0..6 {
        let a = k as f32 + t * 9.0;
        pen.disc(
            [x + a.cos() * r * 0.9, y + a.sin() * r * 0.9],
            2.0 * cs,
            [255.0, 140.0, 40.0],
            0.85,
        );
    }
    pen.line(
        [x, y],
        [x + r * 0.9 + 6.0, y + r + 6.0],
        3.0,
        hex(0x0026_292d),
        1.0,
    );
    pen.disc([x, y], r * 0.9, hex(0x0026_292d), 1.0);
    pen.disc([x, y], r * 0.7, hex(0x003a_3e43), 1.0);
    for (k, food) in FOOD.iter().enumerate() {
        let lift = up * 14.0 + (k % 2) as f32 * up * 4.0;
        pen.disc(
            [x - 3.0 + k as f32 * 2.0, y - 1.0 - lift],
            2.0,
            hex(*food),
            1.0,
        );
    }
}
