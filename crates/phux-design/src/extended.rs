//! Palette entries 16 to 255 generated from a theme, as Ghostty 1.3's
//! `palette-generate` does, so a program's 256-colour indexes wear the
//! theme instead of xterm's stock cube.
//!
//! The 6×6×6 cube (16–231) interpolates in CIELAB between the background
//! at one corner, the foreground at the opposite one and the six ANSI hues
//! (red, green, yellow, blue, magenta, cyan) at the corners between, so
//! `196` is the theme's red and `46` its green. The 24-step grey ramp
//! (232–255) runs from the background to the foreground, both ends left
//! out. With `harmonious`, a light theme's cube and ramp run the other
//! way, so index 16 stays dark as programs expect.

use crate::Rgb8;

/// Entries 16 to 255 for a theme with `bg`, `fg` and the 16 ANSI colours.
#[must_use]
pub fn extended(bg: Rgb8, fg: Rgb8, ansi: [Rgb8; 16], harmonious: bool) -> [Rgb8; 240] {
    let (mut dark, mut light) = (lab(bg), lab(fg));
    if harmonious && light[0] < dark[0] {
        std::mem::swap(&mut dark, &mut light);
    }
    let hue = |slot: usize| lab(ansi[slot]);
    let mut out = [Rgb8::BLACK; 240];
    for (r, row) in out[..216].as_chunks_mut::<36>().0.iter_mut().enumerate() {
        let t = step(r, 5);
        let c0 = lerp(dark, hue(1), t);
        let c1 = lerp(hue(2), hue(3), t);
        let c2 = lerp(hue(4), hue(5), t);
        let c3 = lerp(hue(6), light, t);
        for (g, column) in row.as_chunks_mut::<6>().0.iter_mut().enumerate() {
            let t = step(g, 5);
            let (c4, c5) = (lerp(c0, c1, t), lerp(c2, c3, t));
            for (b, entry) in column.iter_mut().enumerate() {
                *entry = rgb(lerp(c4, c5, step(b, 5)));
            }
        }
    }
    for (i, entry) in out[216..].iter_mut().enumerate() {
        *entry = rgb(lerp(dark, light, step(i + 1, 25)));
    }
    out
}

/// `i / n` as a fraction.
fn step(i: usize, n: u32) -> f64 {
    f64::from(u32::try_from(i).unwrap_or(n)) / f64::from(n)
}

fn lerp(a: [f64; 3], b: [f64; 3], t: f64) -> [f64; 3] {
    [0, 1, 2].map(|i| (b[i] - a[i]).mul_add(t, a[i]))
}

/// D65 white in CIE XYZ.
const WHITE: [f64; 3] = [0.950_47, 1.0, 1.088_83];

fn decode(v: u8) -> f64 {
    let c = f64::from(v) / 255.0;
    if c <= 0.040_45 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

fn encode(c: f64) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let v = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055f64.mul_add(c.powf(1.0 / 2.4), -0.055)
    };
    // In 0..=255 after the clamp, so the cast is exact.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to 0..=255 first"
    )]
    let byte = (v * 255.0).round().clamp(0.0, 255.0) as u8;
    byte
}

/// Linear sRGB to CIE XYZ (D65), and back.
const TO_XYZ: [[f64; 3]; 3] = [
    [0.412_456_4, 0.357_576_1, 0.180_437_5],
    [0.212_672_9, 0.715_152_2, 0.072_175],
    [0.019_333_9, 0.119_192, 0.950_304_1],
];
const FROM_XYZ: [[f64; 3]; 3] = [
    [3.240_454_2, -1.537_138_5, -0.498_531_4],
    [-0.969_266, 1.876_010_8, 0.041_556],
    [0.055_643_4, -0.204_025_9, 1.057_225_2],
];

fn times(matrix: [[f64; 3]; 3], v: [f64; 3]) -> [f64; 3] {
    matrix.map(|row| row[0].mul_add(v[0], row[1].mul_add(v[1], row[2] * v[2])))
}

/// CIELAB's companding: linear above its knee, a cube root above it.
const EPSILON: f64 = 216.0 / 24389.0;
const KAPPA: f64 = 24389.0 / 27.0;

/// sRGB to CIELAB (D65).
pub(crate) fn lab(color: Rgb8) -> [f64; 3] {
    let linear = [color.r, color.g, color.b].map(decode);
    let xyz = times(TO_XYZ, linear);
    let compand = |ratio: f64| {
        if ratio > EPSILON {
            ratio.cbrt()
        } else {
            KAPPA.mul_add(ratio, 16.0) / 116.0
        }
    };
    let [fx, fy, fz] = [0, 1, 2].map(|i| compand(xyz[i] / WHITE[i]));
    [
        116.0f64.mul_add(fy, -16.0),
        500.0 * (fx - fy),
        200.0 * (fy - fz),
    ]
}

/// CIELAB (D65) to sRGB, out-of-gamut channels clamped.
fn rgb([lightness, green_red, blue_yellow]: [f64; 3]) -> Rgb8 {
    let fy = (lightness + 16.0) / 116.0;
    let f = [fy + green_red / 500.0, fy, fy - blue_yellow / 200.0];
    let expand = |value: f64| {
        let cube = value * value * value;
        if cube > EPSILON {
            cube
        } else {
            116.0f64.mul_add(value, -16.0) / KAPPA
        }
    };
    let xyz = [0, 1, 2].map(|i| expand(f[i]) * WHITE[i]);
    let [red, green, blue] = times(FROM_XYZ, xyz).map(encode);
    Rgb8 {
        r: red,
        g: green,
        b: blue,
    }
}

#[cfg(test)]
mod tests;
