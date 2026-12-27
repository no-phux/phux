//! A terminal cell's size and the type set in it: the text size, the line
//! height, extra width, weights and OpenType features the person chose
//! (`Typography`), snapped to whole device pixels.

use phux_client_runtime::draw::underline::Lines;
use rune::text::advance;
use rune::{Family, TextStyle};

use crate::num;

/// How the terminal's text is set, as Settings and `[rune]` choose it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Typography {
    /// The line's height as a multiple of the text size.
    pub line_height: f32,
    /// Width added to each cell, as a fraction of the text size.
    pub cell_width: f32,
    /// The regular face's weight; bold is 300 heavier, at most 900.
    pub weight: u16,
    /// OpenType features as a CSS `font-feature-settings` list; empty is
    /// the face's defaults (`font_features`).
    pub features: &'static str,
}

/// The line height, cell width and weight a setting may hold.
pub(crate) const LINE_HEIGHTS: (f32, f32) = (1.0, 2.0);
pub(crate) const DEFAULT_LINE_HEIGHT: f32 = 1.3;
pub(crate) const CELL_WIDTHS: (f32, f32) = (-0.2, 0.5);
pub(crate) const WEIGHTS: (u16, u16) = (100, 900);

impl Default for Typography {
    fn default() -> Self {
        Self {
            line_height: DEFAULT_LINE_HEIGHT,
            cell_width: 0.0,
            weight: 400,
            features: "",
        }
    }
}

impl Typography {
    /// These choices held to the ranges a setting may take.
    pub(crate) fn held(self) -> Self {
        let finite = |v: f32, fallback: f32| if v.is_finite() { v } else { fallback };
        Self {
            line_height: finite(self.line_height, DEFAULT_LINE_HEIGHT)
                .clamp(LINE_HEIGHTS.0, LINE_HEIGHTS.1),
            cell_width: finite(self.cell_width, 0.0).clamp(CELL_WIDTHS.0, CELL_WIDTHS.1),
            weight: self.weight.clamp(WEIGHTS.0, WEIGHTS.1),
            features: self.features,
        }
    }

    /// Bold's weight: 300 heavier, as 400 is to 700.
    pub(crate) const fn bold_weight(self) -> u16 {
        let bold = self.weight + 300;
        if bold > WEIGHTS.1 { WEIGHTS.1 } else { bold }
    }
}

/// One cell's size in points, snapped to whole device pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Metrics {
    pub font_size: f32,
    pub scale: f32,
    pub cell_w: f32,
    pub cell_h: f32,
    /// Added to the face's advance so it equals `cell_w`.
    pub(super) tracking: f32,
    /// Where underlines, strikethroughs and overlines go, in device pixels
    /// (`lines::face_lines`): the same in a zoomed view.
    pub(super) lines: Lines,
    /// The regular and bold faces' weights.
    weights: (f32, f32),
    /// OpenType features the text is shaped with, as a CSS
    /// `font-feature-settings` list; empty is the face's defaults.
    pub(super) features: &'static str,
}

impl Metrics {
    /// The default typography's cells at `font_size` and `scale`.
    #[cfg(test)]
    pub(crate) fn new(font_size: f32, scale: f32) -> Self {
        Self::set(font_size, scale, Typography::default())
    }

    /// `typography`'s cells at `font_size` and `scale`.
    pub(crate) fn set(font_size: f32, scale: f32, typography: Typography) -> Self {
        let typography = typography.held();
        let scale = if scale > 0.0 { scale } else { 1.0 };
        let face = TextStyle::new(font_size, f32::from(typography.weight)).family(Family::Mono);
        // Ten cells, so a fractional advance survives the measurement.
        let natural = advance("MMMMMMMMMM", face) / 10.0;
        let natural = if natural > 0.0 {
            natural
        } else {
            font_size * 0.6
        };
        let snap = |points: f32| ((points * scale).round().max(1.0)) / scale;
        let cell_w = snap(typography.cell_width.mul_add(font_size, natural));
        let cells = Self {
            font_size,
            scale,
            cell_w,
            cell_h: snap(font_size * typography.line_height),
            tracking: cell_w - natural,
            lines: Lines::new(0, 0.0, 0.0, 0.0),
            weights: (
                f32::from(typography.weight),
                f32::from(typography.bold_weight()),
            ),
            features: typography.features,
        };
        Self {
            lines: super::lines::face_lines(&cells),
            ..cells
        }
    }

    /// The same cells in a view zoomed `k` times (`Cx::zoom`): the same
    /// device pixels, in points `k` times smaller. Measuring at the zoomed
    /// size instead would shape a smaller face and drift a pixel.
    pub fn zoomed(self, k: f32) -> Self {
        Self {
            font_size: self.font_size / k,
            scale: self.scale * k,
            cell_w: self.cell_w / k,
            cell_h: self.cell_h / k,
            tracking: self.tracking / k,
            ..self
        }
    }

    /// The integer cell `RESIZE_TERMINAL` reports, in device pixels.
    pub fn cell_px(&self) -> (u16, u16) {
        let px = |points: f32| {
            num::sat_u16(
                (points * self.scale)
                    .round()
                    .clamp(1.0, f32::from(u16::MAX)),
            )
        };
        (px(self.cell_w), px(self.cell_h))
    }

    /// Whole cells that fit in `size` points; at least one each way.
    pub fn fit(&self, size: [f32; 2]) -> (u16, u16) {
        let cells =
            |points: f32, cell: f32| num::sat_u16((points / cell).floor().clamp(1.0, 500.0));
        (cells(size[0], self.cell_w), cells(size[1], self.cell_h))
    }

    /// The cell under a point in the grid's own points, clamped to the grid.
    pub fn cell_at(&self, x: f32, y: f32, cols: u16, rows: u16) -> (u16, u16) {
        let clamp = |v: f32, cell: f32, n: u16| {
            num::sat_u16(
                (v / cell)
                    .floor()
                    .clamp(0.0, f32::from(n.saturating_sub(1))),
            )
        };
        (clamp(x, self.cell_w, cols), clamp(y, self.cell_h, rows))
    }

    /// What a row's memo key needs of these cells: anything that changes
    /// how its text is set.
    pub(super) const fn key(&self) -> (u32, u32, u32, u32, u32, &'static str, Lines) {
        (
            self.cell_w.to_bits(),
            self.cell_h.to_bits(),
            self.font_size.to_bits(),
            self.weights.0.to_bits(),
            self.weights.1.to_bits(),
            self.features,
            self.lines,
        )
    }

    pub(super) const fn style(&self, bold: bool, italic: bool) -> TextStyle {
        let weight = if bold { self.weights.1 } else { self.weights.0 };
        let style = TextStyle::new(self.font_size, weight)
            .family(Family::Mono)
            .lh(self.cell_h)
            .tracking(self.tracking)
            .features(self.features);
        if italic { style.italic() } else { style }
    }
}
