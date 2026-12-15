// style-literals: illustration
//! The plate: the window ground's ordered-dither texture.
//!
//! One texture language across phux: the catalog's texture-pack themes,
//! the site's landing plate, and this — Bayer 4x4 thresholds over a silt
//! strata gradient, drawn in the theme's own ink with sparse accent
//! cells. It sits on the ground only (sidebar, titlebar band, stage
//! gutters); pane cards and the terminal grid stay clean, so text
//! contrast is the solver's, untouched. Off under increased contrast,
//! reduce transparency, and forced colours, like glass.

use rune::{Color, El, Shape, canvas};

use super::{Cover, Paint, Tokens};

const BAYER: [[u8; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];
const CELL: f32 = 9.0;

/// How much ink a cell at normalized `(u, v)` carries, 0..1: a silt band
/// sweeping diagonally, strata ripples inside it, corners falling off.
fn density(u: f32, v: f32) -> f32 {
    let band = (-((v - (0.78 - 0.55 * u)) * 2.6).powi(2)).exp();
    let strata = 0.16 * (u * 22.0 + v * 9.0).sin() + 0.1 * (v * 34.0 - u * 6.0).sin();
    let glow = (-((u - 0.62).powi(2) + (v - 0.42).powi(2)) * 3.2).exp();
    (band * 0.82 + strata * band + glow * 0.34 - 0.08).clamp(0.0, 1.0)
}

/// The dither cells for a `w` by `h` ground, in `ink` with sparse
/// `accent` cells in the bright core. Pure, so tests pin the field.
fn field(w: f32, h: f32, ink: Color, accent: Color) -> Shape {
    let mut shape = Shape::new();
    if w <= 0.0 || h <= 0.0 {
        return shape;
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (cols, rows) = ((w / CELL).ceil() as u32, (h / CELL).ceil() as u32);
    for gy in 0..rows {
        for gx in 0..cols {
            let (x, y) = (gx as f32 * CELL, gy as f32 * CELL);
            let d = density((x + CELL / 2.0) / w, (y + CELL / 2.0) / h);
            let threshold = (f32::from(BAYER[(gy % 4) as usize][(gx % 4) as usize]) + 0.5) / 16.0;
            if d <= threshold {
                continue;
            }
            let size = if d > 0.78 {
                4.0
            } else if d > 0.5 {
                3.0
            } else {
                2.0
            };
            let at = [(x + (CELL - size) / 2.0), (y + (CELL - size) / 2.0)];
            // Sparse accent cells in the bright core; ink elsewhere, its
            // alpha following the band so the plate reads as print, not noise.
            let color = if d > 0.55 && (gx * 31 + gy * 17) % 23 == 0 {
                accent.alpha(0.32)
            } else {
                ink.alpha(0.04 + d * 0.11)
            };
            shape = shape.fill(
                vec![
                    at,
                    [at[0] + size, at[1]],
                    [at[0] + size, at[1] + size],
                    [at[0], at[1] + size],
                ],
                color,
            );
        }
    }
    shape
}

/// The plate over the window ground, sized from the last layout. `None`
/// where texture would fight the person's accessibility settings, or
/// before the first layout reports a size. Built once per size and ink:
/// the window's view builds every frame a terminal streams, and the field
/// is thousands of cells to compute, shape and paint.
pub(super) fn plate(t: &Tokens, w: f32, h: f32) -> Option<El> {
    if !t.glass_allowed() || w <= 0.0 || h <= 0.0 {
        return None;
    }
    let ink = t.roles.text.text.paint();
    let accent = t.roles.accent.accent.paint();
    let version = (w.to_bits(), h.to_bits(), ink, accent);
    Some(rune::memo("plate", version, || {
        crate::perf::PLATES.incr();
        canvas(field(w, h, ink, accent))
            .key("plate")
            .cover()
            .inert()
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_is_deterministic_and_bounded() {
        let ink = Color::WHITE;
        let accent = Color::BLACK;
        // Same size, same field: no clock, no randomness.
        let a = format!("{:?}", field(900.0, 600.0, ink, accent));
        let b = format!("{:?}", field(900.0, 600.0, ink, accent));
        assert_eq!(a, b);
        assert!(!a.is_empty());
        // Degenerate sizes draw nothing rather than dividing by zero.
        let _ = field(0.0, 600.0, ink, accent);
        let _ = field(900.0, 0.0, ink, accent);
    }

    #[test]
    fn density_peaks_in_the_band_and_falls_off() {
        // On the band's centre line at mid-window vs a far corner.
        let on_band = density(0.5, 0.78 - 0.55 * 0.5);
        let corner = density(0.02, 0.02);
        assert!(on_band > 0.6, "on band: {on_band}");
        assert!(corner < on_band * 0.5, "corner: {corner}");
        for u in [0.0, 0.25, 0.5, 0.75, 1.0] {
            for v in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let d = density(u, v);
                assert!((0.0..=1.0).contains(&d), "density({u}, {v}) = {d}");
            }
        }
    }
}
