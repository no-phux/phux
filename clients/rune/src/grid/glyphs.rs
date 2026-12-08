//! One row's text runs as elements. Text whose every character is exactly a
//! cell wide in the chosen face (ASCII, and Cyrillic, Greek, accented Latin
//! or arrows the face draws itself) stays one shaped string on the cell
//! grid in the terminal's left-to-right cell order, as other terminals
//! shape runs. Everything else gets its column back: right-to-left letters,
//! which bidi reordering would move within a run, are each set alone; a
//! line, shade, braille or Powerline character is drawn from the cell's
//! edges, and any other glyph is shaped alone, set smaller when a
//! fallback face's glyph is wider than its cells, and clipped to them, so it
//! can't shift the text after it or spill onto its neighbours.

use std::cell::RefCell;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

use crate::num;
use phux_client_runtime::draw::TextRun;
use phux_client_runtime::draw::boxes::{self, Bend, Piece, Rect};
use rune::text::advance;
use rune::{Color, El, TextStyle, el, text};

use super::lines::points;
use super::{Metrics, faint, missing};
use crate::perf;

/// How far back a piece looks for one to join: a double line alternates
/// between its two bars, and a cell may hold four arms.
const JOIN_REACH: usize = 6;

/// A filled rectangle in device pixels, within the row.
struct Quad {
    rect: Rect,
    color: Color,
}

/// What one row's text comes to.
pub(super) struct Marks<'m> {
    metrics: &'m Metrics,
    els: Vec<El>,
    quads: Vec<Quad>,
}

impl<'m> Marks<'m> {
    pub(super) const fn new(metrics: &'m Metrics) -> Self {
        Self {
            metrics,
            els: Vec::new(),
            quads: Vec::new(),
        }
    }

    pub(super) fn into_els(self) -> Vec<El> {
        let scale = self.metrics.scale;
        let mut els = self.els;
        els.extend(self.quads.into_iter().map(|quad| {
            let (x, y, width, height) = points(quad.rect, scale);
            el().absolute(x, y).size(width, height).fill(quad.color)
        }));
        els
    }

    /// Add one run, whose text is `content`.
    pub(super) fn run(&mut self, content: &str, run: &TextRun<Color>) {
        let style = self.metrics.style(run.face.bold, run.face.italic);
        let color = faint(run.color, run.faint);
        if content.is_ascii() {
            self.plain(content, run.col, style, color);
            return;
        }
        if run.lone {
            if content.starts_with(super::images::PLACEHOLDER) {
                // The image layer draws this cell.
                return;
            }
            if content.chars().any(missing::nothing_draws) {
                self.empty_box(run.col, run.cells, color);
            } else {
                self.glyph(content, run.col, run.cells, style, color);
            }
            return;
        }
        let mut plain: Option<(usize, u16)> = None;
        for (col, (at, ch)) in (run.col..).zip(content.char_indices()) {
            if ch.is_ascii() || fits_cell(ch, style) {
                plain.get_or_insert((at, col));
                continue;
            }
            if let Some((from, first)) = plain.take() {
                self.plain(&content[from..at], first, style, color);
            }
            // Drawn from the cell before asking for a face: none installed
            // has the sextants or octants, and they are not empty boxes.
            if ch == super::images::PLACEHOLDER || self.drawn(ch, col, color) {
                continue;
            }
            if missing::nothing_draws(ch) {
                self.empty_box(col, 1, color);
            } else {
                let end = at + ch.len_utf8();
                self.glyph(&content[at..end], col, 1, style, color);
            }
        }
        if let Some((from, first)) = plain {
            self.plain(&content[from..], first, style, color);
        }
    }

    /// Characters that each fill one cell, without the blanks at their ends.
    fn plain(&mut self, content: &str, col: u16, style: TextStyle, color: Color) {
        let Some((glyphs, col)) = unblanked(content, col) else {
            return;
        };
        let x = f32::from(col) * self.metrics.cell_w;
        perf::SHAPED.incr();
        // A terminal has already put each character in its cell: no bidi
        // reordering (UAX #9) may move one out of it.
        self.els.push(
            text(glyphs)
                .text_byte_order(true)
                .absolute(x, 0.0)
                .font(style)
                .color(color)
                .single_line(),
        );
    }

    /// A glyph alone, fitted to and cut at the edges of its cells.
    fn glyph(&mut self, content: &str, col: u16, cells: u16, style: TextStyle, color: Color) {
        let m = self.metrics;
        let room = f32::from(cells) * m.cell_w;
        let style = fitted(content, style, room);
        perf::SHAPED.incr();
        self.els.push(
            el().absolute(f32::from(col) * m.cell_w, 0.0)
                .size(room, m.cell_h)
                .clip_rounded(0.0)
                .child(text(content).font(style).color(color).single_line()),
        );
    }

    /// What a character no face has looks like: an empty box in its cells,
    /// drawn here so it is never shaped (`missing`).
    fn empty_box(&mut self, col: u16, cells: u16, color: Color) {
        let m = self.metrics;
        let device = |points: f32| num::sat_i32((points * m.scale).round());
        let (left, right) = (
            device(f32::from(col) * m.cell_w),
            device(f32::from(col + cells) * m.cell_w),
        );
        let inset = ((right - left) / 6).max(1);
        let (left, right) = (left + inset, right - inset);
        let (top, bottom) = (device(m.cell_h * 0.2), device(m.cell_h * 0.8));
        let line = device(1.0).max(1);
        for rect in [
            (left, top, right, top + line),
            (left, bottom - line, right, bottom),
            (left, top, left + line, bottom),
            (right - line, top, right, bottom),
        ] {
            self.quads.push(Quad { rect, color });
        }
    }

    /// Draw `ch` from its cell's edges, when it is drawn rather than set.
    fn drawn(&mut self, ch: char, col: u16, color: Color) -> bool {
        let m = self.metrics;
        let device = |points: f32| num::sat_i32((points * m.scale).round());
        let cell = boxes::Cell {
            left: device(f32::from(col) * m.cell_w),
            top: 0,
            right: device(f32::from(col + 1) * m.cell_w),
            bottom: device(m.cell_h),
        };
        let Some(pieces) = boxes::pieces(ch, cell) else {
            return false;
        };
        for piece in pieces {
            self.piece(piece, color);
        }
        true
    }

    fn piece(&mut self, piece: Piece, color: Color) {
        if let Some(line) = piece.bend {
            self.els
                .push(bent(piece.rect, line, self.metrics.scale, color));
            return;
        }
        let color = color.alpha(color.a * piece.coverage);
        let rect = piece.rect;
        let joined = self.quads.iter_mut().rev().take(JOIN_REACH).find(|quad| {
            let (_, top, right, bottom) = quad.rect;
            quad.color == color && right == rect.0 && top == rect.1 && bottom == rect.3
        });
        match joined {
            Some(quad) => quad.rect.2 = rect.2,
            None => self.quads.push(Quad { rect, color }),
        }
    }
}

/// `content`, a cell per character from `col`, without the blanks at its
/// ends, and the column it then starts at; `None` when it is all blank.
fn unblanked(content: &str, col: u16) -> Option<(&str, u16)> {
    let trimmed = content.trim_end();
    let glyphs = trimmed.trim_start();
    if glyphs.is_empty() {
        return None;
    }
    // Characters, not bytes: a blank before Cyrillic is still one cell.
    let blanks = trimmed[..trimmed.len() - glyphs.len()].chars().count();
    let skipped = u16::try_from(blanks).unwrap_or(u16::MAX);
    Some((glyphs, col.saturating_add(skipped)))
}

/// Whether `ch` lands on the cell grid in a run as ASCII does: the face
/// `style` resolves it to draws it a cell wide, it is not a character the
/// grid draws itself or boxes because no face has it, and it is not one
/// bidi reordering or Arabic joining would move or reshape within a run
/// (`reorders`). Asked once per character, style and set of fonts on each
/// thread.
pub(super) fn fits_cell(ch: char, style: TextStyle) -> bool {
    /// Answers by character and style hash, and the font epoch they hold for.
    type Answers = (u64, HashMap<(char, u64), bool>);
    thread_local! {
        static FITS: RefCell<Answers> = RefCell::default();
    }
    if ch == super::images::PLACEHOLDER
        || boxes::draws(ch)
        || missing::nothing_draws(ch)
        || reorders(ch)
    {
        return false;
    }
    let epoch = rune::text::font_epoch();
    FITS.with_borrow_mut(|(seen, fits)| {
        // New fonts or families (Settings' font) measure again.
        if *seen != epoch || fits.len() >= 4096 {
            *seen = epoch;
            fits.clear();
        }
        let key = (ch, {
            let mut state = std::collections::hash_map::DefaultHasher::new();
            style.hash(&mut state);
            state.finish()
        });
        *fits.entry(key).or_insert_with(|| {
            let mut one = [0; 4];
            let cell = advance("M", style);
            (advance(ch.encode_utf8(&mut one), style) - cell).abs() <= 0.01
        })
    })
}

/// Whether `ch` is right-to-left (Hebrew, Arabic, Syriac, Thaana and the
/// like), an Arabic number, or an explicit bidi embedding, override
/// or isolate. Each keeps a cell of its own, as before runs were shaped:
/// alone, it can neither be reordered nor joined to its neighbours.
fn reorders(ch: char) -> bool {
    use icu_properties::{CodePointMapData, props::BidiClass};
    matches!(
        CodePointMapData::<BidiClass>::new().get(ch),
        BidiClass::RightToLeft
            | BidiClass::ArabicLetter
            | BidiClass::ArabicNumber
            | BidiClass::LeftToRightEmbedding
            | BidiClass::RightToLeftEmbedding
            | BidiClass::LeftToRightOverride
            | BidiClass::RightToLeftOverride
            | BidiClass::PopDirectionalFormat
            | BidiClass::LeftToRightIsolate
            | BidiClass::RightToLeftIsolate
            | BidiClass::FirstStrongIsolate
            | BidiClass::PopDirectionalIsolate
    )
}

/// `style` for `content` set alone in `room` points: smaller when its glyph,
/// usually a fallback face's (⌘ from a font without it), is wider, as other
/// terminals scale it, so it shows whole instead of cut off. The tracking
/// that makes the chosen face's advance a cell only pads after a lone glyph.
fn fitted(content: &str, style: TextStyle, room: f32) -> TextStyle {
    let wide = advance(content, style);
    // A hundredth of a point: the chosen face's own glyphs measure the cell.
    if wide <= room + 0.01 {
        return style;
    }
    TextStyle {
        size: style.size * (room - style.tracking) / (wide - style.tracking),
        ..style
    }
}

/// A rounded corner. A ring runs past the two open sides and the piece's
/// rectangle cuts it off there. `El::border_sides` could draw just the two
/// sides, but Rune caps a radius at half the box's shorter edge, so on the
/// piece's own box the arc comes out tighter; the larger ring keeps it.
fn bent(rect: Rect, line: Bend, scale: f32, color: Color) -> El {
    let (x, y, width, height) = points(rect, scale);
    let thickness = line.thickness as f32 / scale;
    let radius = line.radius as f32 / scale;
    let past = 2.0 * thickness;
    let mut corners = [0.0; 4];
    corners[usize::from(line.corner)] = radius;
    let left = if matches!(line.corner, 1 | 2) {
        -past
    } else {
        0.0
    };
    let top = if line.corner >= 2 { -past } else { 0.0 };
    el().absolute(x, y)
        .size(width, height)
        .clip_rounded(0.0)
        .child(
            el().absolute(left, top)
                .size(width + past, height + past)
                .corners(corners)
                .border(thickness, color),
        )
}

#[cfg(test)]
mod bend_tests;

#[cfg(test)]
mod tests;
