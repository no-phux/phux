//! Diagonals, Powerline shapes and convex polygons, filled one device row
//! at a time.

use super::{Cell, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Outline {
    /// `╱`, `╲`, `╳`.
    Diagonal { rising: bool, falling: bool },
    /// Powerline solid triangle pointing right (or left).
    Arrow { right: bool },
    /// Powerline thin chevron.
    Chevron { right: bool },
    /// Powerline solid half disc, flat side left (`right`) or right.
    Half { right: bool },
    /// Powerline half-disc outline.
    Ring { right: bool },
    /// `◢◣◤◥`: the half of the cell under a diagonal, by its square corner:
    /// 0 bottom-right, 1 bottom-left, 2 top-left, 3 top-right.
    Corner(u8),
    /// Powerline Extra's trapezoids, U+E0D2 (`right`) and U+E0D4: an upper
    /// and a lower wedge from one full edge, split by a light rule's gap.
    Trapezoid { right: bool },
}

/// A line's horizontal half-width when it is `stroke` thick and runs `dx`
/// across per `dy` down.
pub(super) fn half_width(stroke: f32, dx: f32, dy: f32) -> f32 {
    stroke / 2. * (1. + (dx / dy).powi(2)).sqrt()
}

/// `outline` filled one device row at a time: whole pixels inside each span,
/// and the span's fractional ends as partially covered pixels.
pub(super) fn raster(grid: &Cell, light: i32, outline: Outline) -> Vec<(Rect, f32)> {
    let (width, height) = (
        (grid.right - grid.left) as f32,
        (grid.bottom - grid.top) as f32,
    );
    let stroke = light as f32;
    rows(grid, 1., |y| spans(outline, (width, height), stroke, y))
}

/// `outline`'s spans across the row whose middle is `y` pixels down a
/// `width` × `height` cell.
fn spans(outline: Outline, (width, height): (f32, f32), stroke: f32, y: f32) -> Vec<(f32, f32)> {
    let half = |dx: f32, dy: f32| half_width(stroke, dx, dy);
    // How far from the middle row, -1 at the top to 1 at the bottom.
    let from_middle = 2. * y / height - 1.;
    let mirror = |right: bool, (a, b): (f32, f32)| {
        if right {
            (a, b)
        } else {
            (width - b, width - a)
        }
    };
    let mut spans: Vec<(f32, f32)> = Vec::new();
    match outline {
        Outline::Diagonal { rising, falling } => {
            let reach = half(width, height);
            if rising {
                let x = width * (1. - y / height);
                spans.push((x - reach, x + reach));
            }
            if falling {
                let x = width * y / height;
                spans.push((x - reach, x + reach));
            }
        }
        Outline::Arrow { right } => {
            spans.push(mirror(right, (0., width * (1. - from_middle.abs()))));
        }
        Outline::Chevron { right } => {
            let x = width * (1. - from_middle.abs());
            let reach = half(width, height / 2.);
            spans.push(mirror(right, (x - reach, x + reach)));
        }
        Outline::Half { right } => {
            let x = width * (1. - from_middle.powi(2)).max(0.).sqrt();
            spans.push(mirror(right, (0., x)));
        }
        Outline::Ring { right } => {
            let outer = width * (1. - from_middle.powi(2)).max(0.).sqrt();
            // The inner edge is the same curve, `stroke` in from the outer.
            let (inner_width, inner_height) = (width - stroke, height / 2. - stroke);
            let dy = (y - height / 2.).abs();
            let inner = if dy < inner_height {
                inner_width * (1. - (dy / inner_height).powi(2)).sqrt()
            } else {
                0.
            };
            spans.push(mirror(right, (inner.max(0.), outer)));
        }
        Outline::Corner(corner) => {
            let x = width * y / height;
            spans.push(match corner {
                0 => (width - x, width),
                1 => (0., x),
                2 => (0., width - x),
                _ => (x, width),
            });
        }
        Outline::Trapezoid { right } => {
            // Full width at the cell's top and bottom edges, half of it where
            // each wedge stops short of the middle.
            let reach = height / 2. - stroke / 2.;
            let from_edge = y.min(height - y);
            if reach > 0. && from_edge < reach {
                let x = width - width / 2. * from_edge / reach;
                spans.push(mirror(right, (0., x)));
            }
        }
    }
    spans
}

/// The spans `spans` gives for each device row, by the row's middle in
/// pixels from the cell's top, filled at `coverage`: whole pixels inside
/// each span and its fractional ends as partially covered pixels.
pub(super) fn rows(
    grid: &Cell,
    coverage: f32,
    spans: impl Fn(f32) -> Vec<(f32, f32)>,
) -> Vec<(Rect, f32)> {
    let width = (grid.right - grid.left) as f32;
    let mut pieces = Vec::new();
    for row in 0..(grid.bottom - grid.top) {
        let top = grid.top + row;
        for (a, b) in spans(row as f32 + 0.5) {
            let (a, b) = (a.clamp(0., width), b.clamp(0., width));
            if b <= a {
                continue;
            }
            let (full_a, full_b) = (a.ceil(), b.floor());
            let x = |at: f32| grid.left + at as i32;
            if full_b > full_a {
                pieces.push(((x(full_a), top, x(full_b), top + 1), coverage));
            }
            if full_a > a {
                let end = full_a.min(b);
                let rect = (x(a.floor()), top, x(a.floor()) + 1, top + 1);
                pieces.push((rect, (end - a) * coverage));
            }
            if b > full_b && full_b >= full_a {
                let rect = (x(full_b), top, x(full_b) + 1, top + 1);
                pieces.push((rect, (b - full_b) * coverage));
            }
        }
    }
    pieces
}

/// Where a horizontal line at `y` crosses the convex polygon `points`: its
/// leftmost and rightmost crossings, or `None` when it misses.
pub(super) fn convex_span(points: &[[f32; 2]], y: f32) -> Option<(f32, f32)> {
    let mut span: Option<(f32, f32)> = None;
    for (i, &[x0, y0]) in points.iter().enumerate() {
        let [x1, y1] = points[(i + 1) % points.len()];
        let (low, high) = if y0 < y1 { (y0, y1) } else { (y1, y0) };
        if y < low || y >= high {
            continue;
        }
        let x = x0 + (x1 - x0) * (y - y0) / (y1 - y0);
        span = Some(span.map_or((x, x), |(a, b)| (a.min(x), b.max(x))));
    }
    span
}
