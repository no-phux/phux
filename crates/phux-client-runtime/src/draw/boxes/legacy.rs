//! Symbols for Legacy Computing (U+1FB3C–U+1FB9F) and its supplement's
//! octants (U+1CD00–U+1CDE5): smooth mosaics, wedges, eighth blocks,
//! half shades, checkerboards and hatches, drawn from the cell's edges as
//! Ghostty's sprite font draws them, so mosaic art and progress bars join
//! across cells at any line height.

use super::outline::{convex_span, half_width, rows};
use super::{Cell, Piece, Rect};

/// Ghostty's medium shade, the half shades' and the shaded wedges'.
const MEDIUM: f32 = 0.5;

/// U+1FB3C–U+1FB67, in order: each a convex outline through the cell's
/// lattice points, one bit each in boundary order: top-left, upper left
/// (a third down), lower left (two thirds), bottom-left, bottom centre,
/// bottom-right, lower right, upper right, top-right, top centre.
const MOSAICS: [u16; 44] = [
    0b00_0001_1100,
    0b00_0010_1100,
    0b00_0001_1010,
    0b00_0010_1010,
    0b00_0001_1001,
    0b11_0010_1010,
    0b01_0010_1010,
    0b11_0010_1100,
    0b01_0010_1100,
    0b11_0010_1000,
    0b00_1010_1100,
    0b00_0111_0000,
    0b00_0110_1000,
    0b00_1011_0000,
    0b00_1010_1000,
    0b01_0011_0000,
    0b10_1010_1001,
    0b00_1010_1001,
    0b10_0110_1001,
    0b00_0110_1001,
    0b10_0010_1001,
    0b00_0110_1010,
    0b01_0011_0101,
    0b01_0010_0101,
    0b01_0011_0011,
    0b01_0010_0011,
    0b01_0011_0001,
    0b10_0000_0011,
    0b01_0000_0011,
    0b10_0000_0101,
    0b01_0000_0101,
    0b10_0000_1001,
    0b01_1000_0101,
    0b01_0101_1001,
    0b01_0100_1001,
    0b01_1001_1001,
    0b01_1000_1001,
    0b01_0001_1001,
    0b11_1000_0000,
    0b01_1000_0001,
    0b11_0100_0000,
    0b01_0100_0001,
    0b11_0010_0000,
    0b01_0100_0011,
];

/// The 2×4 patterns Unicode left out of the octants because another
/// character already draws them (blocks, quadrants, eighths): octant `n`
/// is the `n`th pattern not here, bit 0 top-left … bit 7 bottom-right.
const OCTANT_GAPS: [u8; 26] = [
    0, 1, 2, 3, 5, 10, 15, 20, 40, 63, 64, 80, 85, 90, 95, 128, 160, 165, 170, 175, 192, 240, 245,
    250, 252, 255,
];

/// `(left, top, right, bottom)` in eighths of the cell, and coverage.
type Eighths = ((u8, u8, u8, u8), f32);

/// Whether this module draws `code`. U+1FB93 is unassigned.
pub(super) const fn draws(code: u32) -> bool {
    matches!(code, 0x1fb3c..=0x1fb92 | 0x1fb94..=0x1fb9f | 0x1cd00..=0x1cde5)
}

/// The pieces that draw `code` in `grid`, whose light rule is `light`.
pub(super) fn pieces(code: u32, grid: &Cell, light: i32) -> Vec<Piece> {
    let (w, h) = (
        (grid.right - grid.left) as f32,
        (grid.bottom - grid.top) as f32,
    );
    let shapes = match code {
        0x1fb3c..=0x1fb67 => {
            let outline = mosaic(MOSAICS[(code - 0x1fb3c) as usize], w, h);
            fill(grid, &[outline], false, 1.)
        }
        0x1fb68..=0x1fb6f => {
            let edge = (code - 0x1fb68) % 4;
            fill(grid, &[wedge(edge, w, h)], code < 0x1fb6c, 1.)
        }
        0x1fb95 | 0x1fb96 => checkerboard(grid, i32::from(code == 0x1fb96)),
        0x1fb98 | 0x1fb99 => hatch(grid, light, code == 0x1fb99),
        0x1fb9a | 0x1fb9b => {
            let first = u32::from(code == 0x1fb9a);
            let wedges = [wedge(first, w, h), wedge(first + 2, w, h)];
            fill(grid, &wedges, false, 1.)
        }
        0x1fb9c..=0x1fb9f => fill(grid, &[corner(code - 0x1fb9c, w, h)], false, MEDIUM),
        0x1cd00..=0x1cde5 => octant(grid, octant_bits(code - 0x1cd00)),
        _ => eighths(code)
            .into_iter()
            .map(|(at, coverage)| (block(grid, at), coverage))
            .collect(),
    };
    shapes
        .into_iter()
        .filter(|((l, t, r, b), _)| r > l && b > t)
        .map(Piece::partial)
        .collect()
}

/// The outline `bits` picks from the lattice of a `w` × `h` cell.
fn mosaic(bits: u16, w: f32, h: f32) -> Vec<[f32; 2]> {
    let lattice = [
        [0., 0.],
        [0., h / 3.],
        [0., h * 2. / 3.],
        [0., h],
        [w / 2., h],
        [w, h],
        [w, h * 2. / 3.],
        [w, h / 3.],
        [w, 0.],
        [w / 2., 0.],
    ];
    (lattice.iter().enumerate())
        .filter(|(bit, _)| bits & (1 << bit) != 0)
        .map(|(_, point)| *point)
        .collect()
}

/// The triangle from one edge to the cell's middle: 0 left, 1 top, 2 right,
/// 3 bottom.
fn wedge(edge: u32, w: f32, h: f32) -> Vec<[f32; 2]> {
    let middle = [(w / 2.).round(), (h / 2.).round()];
    let (a, b) = match edge {
        0 => ([0., 0.], [0., h]),
        1 => ([w, 0.], [0., 0.]),
        2 => ([w, h], [w, 0.]),
        _ => ([0., h], [w, h]),
    };
    vec![middle, a, b]
}

/// The half of the cell on one side of a diagonal, by its square corner:
/// 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left.
fn corner(corner: u32, w: f32, h: f32) -> Vec<[f32; 2]> {
    match corner {
        0 => vec![[0., 0.], [0., h], [w, 0.]],
        1 => vec![[0., 0.], [w, h], [w, 0.]],
        2 => vec![[w, 0.], [w, h], [0., h]],
        _ => vec![[0., 0.], [0., h], [w, h]],
    }
}

/// The convex `outlines` filled at `coverage`, or everything outside them
/// when `inverse`.
fn fill(grid: &Cell, outlines: &[Vec<[f32; 2]>], inverse: bool, coverage: f32) -> Vec<(Rect, f32)> {
    let width = (grid.right - grid.left) as f32;
    rows(grid, coverage, |y| {
        let inside = outlines
            .iter()
            .filter_map(|outline| convex_span(outline, y));
        if !inverse {
            return inside.collect();
        }
        match inside.reduce(|(a, b), (c, d)| (a.min(c), b.max(d))) {
            Some((a, b)) => vec![(0., a), (b, width)],
            None => vec![(0., width)],
        }
    })
}

/// A block from eighths of the cell, on whole device pixels.
fn block(grid: &Cell, (x0, y0, x1, y1): (u8, u8, u8, u8)) -> Rect {
    let (left, right) = snapped(grid.left, grid.right, x0, x1);
    let (top, bottom) = snapped(grid.top, grid.bottom, y0, y1);
    (left, top, right, bottom)
}

/// Eighths `from..to` of `start..end`, rounded to whole device pixels; at
/// least one pixel, so an eighth of a small cell still shows.
pub(super) fn snapped(start: i32, end: i32, from: u8, to: u8) -> (i32, i32) {
    let edge = |eighths: u8| start + (i32::from(eighths) * (end - start) + 4) / 8;
    let (a, b) = (edge(from), edge(to));
    if b > a {
        return (a, b);
    }
    let a = a.min(end - 1).max(start);
    (a, a + 1)
}

/// The eighth blocks, their combinations and the half shades.
fn eighths(code: u32) -> Vec<Eighths> {
    const UPPER: (u8, u8, u8, u8) = (0, 0, 8, 1);
    const LOWER: (u8, u8, u8, u8) = (0, 7, 8, 8);
    const LEFT: (u8, u8, u8, u8) = (0, 0, 1, 8);
    const RIGHT: (u8, u8, u8, u8) = (7, 0, 8, 8);
    let solid = |at| (at, 1.);
    let shade = |at| (at, MEDIUM);
    let eighth = |from: u32| u8::try_from(from).unwrap_or(0);
    match code {
        0x1fb70..=0x1fb75 => {
            let n = eighth(code - 0x1fb70 + 1);
            vec![solid((n, 0, n + 1, 8))]
        }
        0x1fb76..=0x1fb7b => {
            let n = eighth(code - 0x1fb76 + 1);
            vec![solid((0, n, 8, n + 1))]
        }
        0x1fb7c => vec![solid(LEFT), solid(LOWER)],
        0x1fb7d => vec![solid(LEFT), solid(UPPER)],
        0x1fb7e => vec![solid(RIGHT), solid(UPPER)],
        0x1fb7f => vec![solid(RIGHT), solid(LOWER)],
        0x1fb80 => vec![solid(UPPER), solid(LOWER)],
        0x1fb81 => [0, 2, 4, 7].map(|n| solid((0, n, 8, n + 1))).to_vec(),
        0x1fb82..=0x1fb86 => vec![solid((0, 0, 8, [2, 3, 5, 6, 7][(code - 0x1fb82) as usize]))],
        0x1fb87..=0x1fb8b => vec![solid((
            8 - [2, 3, 5, 6, 7][(code - 0x1fb87) as usize],
            0,
            8,
            8,
        ))],
        0x1fb8c => vec![shade((0, 0, 4, 8))],
        0x1fb8d => vec![shade((4, 0, 8, 8))],
        0x1fb8e => vec![shade((0, 0, 8, 4))],
        0x1fb8f => vec![shade((0, 4, 8, 8))],
        0x1fb90 => vec![shade((0, 0, 8, 8))],
        0x1fb91 => vec![solid((0, 0, 8, 4)), shade((0, 4, 8, 8))],
        0x1fb92 => vec![shade((0, 0, 8, 4)), solid((0, 4, 8, 8))],
        0x1fb94 => vec![shade((0, 0, 4, 8)), solid((4, 0, 8, 8))],
        0x1fb97 => vec![solid((0, 2, 8, 4)), solid((0, 6, 8, 8))],
        _ => Vec::new(),
    }
}

/// Four squares across and as many down as keep them square, alternating;
/// `parity` 1 starts with the top-left empty.
fn checkerboard(grid: &Cell, parity: i32) -> Vec<(Rect, f32)> {
    let (w, h) = (grid.right - grid.left, grid.bottom - grid.top);
    let across = 4;
    let down = ((4 * h) as f32 / w.max(1) as f32).round().max(1.) as i32;
    let mut squares = Vec::new();
    for x in 0..across {
        for y in 0..down {
            if (x + y) % 2 == parity {
                let (x0, x1) = (w * x / across, w * (x + 1) / across);
                let (y0, y1) = (h * y / down, h * (y + 1) / down);
                let rect = (grid.left + x0, grid.top + y0, grid.left + x1, grid.top + y1);
                squares.push((rect, 1.));
            }
        }
    }
    squares
}

/// Light diagonals two rules apart, top-left to bottom-right (or, when
/// `rising`, bottom-left to top-right), filling the cell.
fn hatch(grid: &Cell, light: i32, rising: bool) -> Vec<(Rect, f32)> {
    let (w, h) = (grid.right - grid.left, grid.bottom - grid.top);
    let lines = (w / (2 * light).max(1)).max(1);
    let (width, height) = (w as f32, h as f32);
    let stride = (width / lines as f32).round();
    let reach = half_width(light as f32, width, height);
    rows(grid, 1., |y| {
        (-lines..=lines)
            .map(|i| {
                let x = i as f32 * stride + width * y / height;
                let x = if rising { width - x } else { x };
                (x - reach, x + reach)
            })
            .collect()
    })
}

/// The `index`th octant's 2×4 pattern.
pub(super) fn octant_bits(index: u32) -> u8 {
    (0..=u8::MAX)
        .filter(|bits| !OCTANT_GAPS.contains(bits))
        .nth(index as usize)
        .unwrap_or(0)
}

/// A 2×4 grid split on whole device pixels.
fn octant(grid: &Cell, bits: u8) -> Vec<(Rect, f32)> {
    let middle = grid.left + (grid.right - grid.left) / 2;
    let height = grid.bottom - grid.top;
    let row = |index: i32| grid.top + height * index / 4;
    (0..8)
        .filter(|bit| bits & (1 << bit) != 0)
        .map(|bit| {
            let (x0, x1) = if bit % 2 == 0 {
                (grid.left, middle)
            } else {
                (middle, grid.right)
            };
            ((x0, row(bit / 2), x1, row(bit / 2 + 1)), 1.)
        })
        .collect()
}
