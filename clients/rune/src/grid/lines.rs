//! Lines and blocks from the cell's edges: underlines (single, double,
//! dotted, dashed and curly), strikethroughs and overlines where the face
//! puts them (`underline`), and block elements on whole device pixels, so
//! `▀` over `▄` meets without a blurred seam row.

use crate::num;
use phux_client_runtime::draw::boxes::{self, Rect};
use phux_client_runtime::draw::underline::{self, Lines, Mark};
use phux_client_runtime::draw::{BlockCell, Decoration};
use rune::text::ink;
use rune::{Color, El, Shape, canvas, el};

use super::{Metrics, faint};

/// Where the face's lines go in its cells: its baseline and x-height as
/// the text system draws them in a `cell_h` line, measured from the ink of
/// an `x` (a flat foot on the baseline), in device pixels.
pub(super) fn face_lines(m: &Metrics) -> Lines {
    let device = |points: f32| points * m.scale;
    let em = device(m.font_size);
    let cell = num::sat_i32(device(m.cell_h).round());
    let (baseline, x_height) = ink("x", m.style(false, false)).map_or_else(
        || (device(m.cell_h) * 0.77, em * 0.5),
        |x| {
            let [_, top, _, height] = x.bounds;
            (device(top + height), device(height))
        },
    );
    Lines::new(cell, em, baseline, x_height)
}

/// A device rectangle as `(x, y, width, height)` in points.
pub(super) fn points((left, top, right, bottom): Rect, scale: f32) -> (f32, f32, f32, f32) {
    let point = |device: i32| device as f32 / scale;
    (
        point(left),
        point(top),
        point(right - left),
        point(bottom - top),
    )
}

/// A filled device rectangle, placed relative to `origin`'s left edge.
fn quad(rect: Rect, origin: i32, scale: f32, color: Color) -> El {
    let (x, y, width, height) = points((rect.0 - origin, rect.1, rect.2 - origin, rect.3), scale);
    el().absolute(x, y).size(width, height).fill(color)
}

/// The device pixel edges of columns `start..end` across a whole row.
fn span(m: &Metrics, start: u16, end: u16) -> boxes::Cell {
    let device = |points: f32| num::sat_i32((points * m.scale).round());
    boxes::Cell {
        left: device(f32::from(start) * m.cell_w),
        top: 0,
        right: device(f32::from(end) * m.cell_w),
        bottom: device(m.cell_h),
    }
}

/// One underline, strikethrough or overline across its cells.
pub(super) fn decoration(m: &Metrics, line: &Decoration<Color>) -> El {
    let span = span(m, line.start, line.end.max(line.start));
    let cell_w = num::sat_i32((m.cell_w * m.scale).round());
    let color = faint(line.color, line.faint);
    let (x, _, width, height) = points((span.left, 0, span.right, span.bottom), m.scale);
    let marks = underline::marks(line.kind, span, cell_w, m.lines);
    // A bar, the common case, is one element in the row.
    if let [Mark::Rect(rect)] = marks.as_slice() {
        return quad(*rect, 0, m.scale, color);
    }
    let mut quads = Vec::new();
    let mut bands = Shape::new();
    for mark in marks {
        match mark {
            Mark::Rect(rect) => quads.push(quad(rect, span.left, m.scale, color)),
            Mark::Band(outline) => {
                let outline: Vec<[f32; 2]> = outline
                    .into_iter()
                    .map(|[px, py]| [(px - span.left as f32) / m.scale, py / m.scale])
                    .collect();
                bands = bands.fill(outline, color);
            }
        }
    }
    // A line's marks are all bars or all bands: a curl is one canvas, and
    // dots, dashes and double bars one host.
    let host = if quads.is_empty() {
        canvas(bands)
    } else {
        el().children(quads)
    };
    host.absolute(x, 0.0).size(width, height)
}

/// A block element's regions in its cell, each edge on a whole device
/// pixel (`boxes::block`).
pub(super) fn block(m: &Metrics, cell: &BlockCell<Color>) -> El {
    let span = span(m, cell.col, cell.col.saturating_add(1));
    let (x, _, width, height) = points((span.left, 0, span.right, span.bottom), m.scale);
    let color = faint(cell.color, cell.faint);
    let regions = boxes::block(cell.regions, span);
    el().absolute(x, 0.0).size(width, height).children(
        regions
            .into_iter()
            .map(|rect| quad(rect, span.left, m.scale, color)),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_client_runtime::draw::block_regions;

    /// Every block element's edges land on device pixels at 1x, 2x and 3x,
    /// whatever the text size, and `▀` meets `▄` exactly.
    #[test]
    fn blocks_land_on_device_pixels() {
        let blocks = "▀▁▂▃▄▅▆▇█▉▊▋▌▍▎▏▐▔▕▖▗▘▙▚▛▜▝▞▟";
        for scale in [1.0, 2.0, 3.0] {
            for size in 11u8..=16 {
                let m = Metrics::new(f32::from(size), scale);
                let cell = span(&m, 5, 6);
                for ch in blocks.chars() {
                    let regions = block_regions(ch.encode_utf8(&mut [0; 4]).as_bytes()).unwrap();
                    for rect in boxes::block(regions, cell) {
                        let (x, y, w, h) = points(rect, scale);
                        for v in [x, y, x + w, y + h] {
                            let px = v * scale;
                            assert!((px - px.round()).abs() < 1e-3, "{ch} {size}pt {scale}x");
                        }
                        assert!(rect.3 > rect.1 && rect.2 > rect.0, "{ch} shows");
                    }
                }
                let edge = |s: &str| boxes::block(block_regions(s.as_bytes()).unwrap(), cell)[0];
                assert_eq!(edge("▀").3, edge("▄").1, "{size}pt {scale}x");
                assert!(edge("▁").3 - edge("▁").1 >= 1);
            }
        }
    }

    /// The underline is a real line at 2x: two device pixels at 13 points.
    #[test]
    fn lines_are_at_least_two_pixels_at_retina() {
        let m = Metrics::new(13.0, 2.0);
        assert!(m.lines.thickness >= 2, "{:?}", m.lines);
        assert!(m.lines.underline > m.lines.strike);
        let cell = num::sat_i32((m.cell_h * m.scale).round());
        assert!(m.lines.underline + m.lines.thickness <= cell);
        assert_eq!(m.zoomed(1.5).lines, m.lines, "zoom keeps device pixels");
    }
}
