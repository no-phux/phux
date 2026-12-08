//! Underlines, strikethroughs and overlines in integer device pixels.
//!
//! For any toolkit: a single or double bar, a dotted or dashed one, and an
//! undercurl (SGR 4:3), as Ghostty draws them, at the face's own baseline
//! and thickness. Neovim's diagnostics, spell checkers and Helix all use the
//! curl; drawn as a flat bar, an error would look like a link.
//!
//! Dots, dashes and the curl are phase-locked to the grid (column 0 is
//! phase 0), so a line split across runs continues without a hitch.

#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::suboptimal_flops,
    reason = "a cell is a few hundred device pixels"
)]

use super::boxes::{Cell, Rect};
use super::{DecorationKind, Underline};

/// Where a face's lines go in its cells, in device pixels down from the
/// cell's top, and how thick they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Lines {
    /// The cell's height.
    pub cell: i32,
    /// The text's baseline.
    pub baseline: i32,
    /// The top of a single underline.
    pub underline: i32,
    /// The top of a strikethrough.
    pub strike: i32,
    /// Every line's thickness: at least a device pixel.
    pub thickness: i32,
}

impl Lines {
    /// The lines for a face set `em` device pixels big in a `cell` pixels
    /// tall cell, with its baseline `baseline` pixels down and lowercase
    /// `x_height` pixels tall. A line is 0.06 em thick, the usual `post`
    /// table's; an underline sits a tenth of an em below the baseline and a
    /// strikethrough at half the x-height above it.
    #[must_use]
    pub fn new(cell: i32, em: f32, baseline: f32, x_height: f32) -> Self {
        let cell = cell.max(1);
        let thickness = ((em * 0.06).round() as i32).clamp(1, (cell / 4).max(1));
        let baseline = (baseline.round() as i32).clamp(0, cell);
        let below = ((em * 0.1 - thickness as f32 / 2.).round() as i32).max(1);
        let underline = (baseline + below).min(cell - thickness).max(0);
        let middle = baseline as f32 - x_height / 2.;
        let strike = ((middle - thickness as f32 / 2.).round() as i32).clamp(0, cell - thickness);
        Self {
            cell,
            baseline,
            underline,
            strike,
            thickness,
        }
    }
}

/// One mark of a line, in device pixels within the row.
#[derive(Clone, Debug, PartialEq)]
pub enum Mark {
    /// A filled rectangle.
    Rect(Rect),
    /// A filled polygon, antialiased along its edges: one cell's stretch of
    /// an undercurl. Its ends are vertical, on the cell's edges.
    Band(Vec<[f32; 2]>),
}

/// The marks that draw `kind` across `span` (its left and right; its top
/// and bottom are the row's), in cells `cell_w` pixels wide.
#[must_use]
pub fn marks(kind: DecorationKind, span: Cell, cell_w: i32, lines: Lines) -> Vec<Mark> {
    let t = lines.thickness;
    let bar = |top: i32| Mark::Rect((span.left, span.top + top, span.right, span.top + top + t));
    match kind {
        DecorationKind::Strikethrough => vec![bar(lines.strike)],
        DecorationKind::Overline => vec![bar(0)],
        DecorationKind::Underline(Underline::Single) => vec![bar(lines.underline)],
        DecorationKind::Underline(Underline::Double) => {
            let top = lines.underline.min(lines.cell - 3 * t).max(0);
            vec![bar(top), bar(top + 2 * t)]
        }
        DecorationKind::Underline(Underline::Dotted) => {
            repeat(span, (t, 2 * t), (lines.underline, t))
        }
        DecorationKind::Underline(Underline::Dashed) => {
            let dash = ((cell_w + 1) / 2).max(1);
            let gap = ((cell_w + 2) / 4).max(1);
            repeat(span, (dash, dash + gap), (lines.underline, t))
        }
        DecorationKind::Underline(Underline::Curly) => curl(span, cell_w, lines),
    }
}

/// `on` pixels of every `period` across `span`, counted from column 0,
/// `height` pixels tall from `top`.
fn repeat(span: Cell, (on, period): (i32, i32), (top, height): (i32, i32)) -> Vec<Mark> {
    let period = period.max(1);
    let first = span.left.div_euclid(period) * period;
    (first..span.right)
        .step_by(period.unsigned_abs() as usize)
        .filter_map(|start| {
            let (left, right) = (start.max(span.left), (start + on).min(span.right));
            (right > left).then_some(Mark::Rect((
                left,
                span.top + top,
                right,
                span.top + top + height,
            )))
        })
        .collect()
}

/// An undercurl: a sine wave one period per cell, a line `thickness` thick
/// along it, kept between the baseline and the cell's bottom. One band per
/// cell, cut on the cell's edges, so a long curl is many small fills.
fn curl(span: Cell, cell_w: i32, lines: Lines) -> Vec<Mark> {
    let cell_w = cell_w.max(1);
    let t = lines.thickness as f32;
    let (top, bottom) = (lines.baseline as f32, lines.cell as f32);
    let total = (2. * t.max(lines.cell as f32 / 10.) + t)
        .min(bottom - top)
        .max(t);
    // A baseline within a line of the cell's bottom leaves less room than
    // the line itself: the curl rises to keep a line's room in the cell.
    let top = top.min(bottom - total);
    let amplitude = (total - t) / 2.;
    let centre = (lines.underline as f32 + t / 2.).clamp(top + total / 2., bottom - total / 2.);
    let wave = |x: f32| {
        let phase = std::f32::consts::TAU * x / cell_w as f32;
        let slope = -amplitude * std::f32::consts::TAU / cell_w as f32 * phase.cos();
        let half = t / 2. * (1. + slope * slope).sqrt();
        let y = centre - amplitude * phase.sin();
        ((y - half).clamp(top, bottom), (y + half).clamp(top, bottom))
    };
    let first = span.left.div_euclid(cell_w) * cell_w;
    (first..span.right)
        .step_by(cell_w.unsigned_abs() as usize)
        .filter_map(|start| {
            let (left, right) = (start.max(span.left), (start + cell_w).min(span.right));
            if right <= left {
                return None;
            }
            let shift = span.top as f32;
            let upper = (left..=right).map(|x| (x as f32, 0));
            let lower = (left..=right).rev().map(|x| (x as f32, 1));
            let band = upper.chain(lower).map(|(x, edge)| {
                let (top, bottom) = wave(x);
                [x, shift + if edge == 0 { top } else { bottom }]
            });
            Some(Mark::Band(band.collect()))
        })
        .collect()
}

#[cfg(test)]
mod tests;
