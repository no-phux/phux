//! A full-screen program's background carried into the pane's padding
//! (Ghostty's `window-padding-color = extend`), so Neovim or htop painting
//! its own background with SGR 48 shows no theme-coloured frame around it.
//!
//! Under `auto`, as Ghostty decides it, a row's edge extends only when the
//! program painted every cell of the row and none is a Powerline glyph: a
//! shell prompt with one colored segment keeps the theme's padding. The
//! top and bottom padding follow the first and last rows column by column;
//! the sides follow each row's edge cells. `always` extends every edge
//! cell's background; `off` keeps the theme's.

use phux_client_runtime::draw::{Theme, cell_colors, default_colors};
use phux_client_runtime::publication::GridFrame;
use phux_config_core::rune::PaddingColor;
use rune::{Color, El, el, memo};

use super::{Ink, Metrics};

/// Cells `start..end` along one edge, in one colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Span {
    pub start: u16,
    pub end: u16,
    pub color: Color,
}

/// The colors the padding takes on each side; an empty side keeps the
/// pane's ground.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Edges {
    /// Columns of the first row.
    pub top: Vec<Span>,
    /// Columns of the last row.
    pub bottom: Vec<Span>,
    /// Rows, by their first cell.
    pub left: Vec<Span>,
    /// Rows, by their last cell.
    pub right: Vec<Span>,
}

/// Add cell `at` in `color` to `spans`, joining the span it continues.
fn push(spans: &mut Vec<Span>, at: u16, color: Color) {
    if let Some(last) = spans.last_mut()
        && last.end == at
        && last.color == color
    {
        last.end += 1;
        return;
    }
    spans.push(Span {
        start: at,
        end: at + 1,
        color,
    });
}

/// Powerline separators draw a shape against the next cell's colour.
fn powerline(text: &[u8]) -> bool {
    std::str::from_utf8(text)
        .ok()
        .and_then(|text| text.chars().next())
        .is_some_and(|ch| matches!(u32::from(ch), 0xE0B0..=0xE0D7))
}

/// One row's cell backgrounds, `None` for the default.
struct Row {
    cells: Vec<Option<Color>>,
    /// The program painted every cell, none of them a Powerline glyph.
    painted: bool,
}

fn row(frame: &GridFrame, theme: &Theme<Color>, defaults: (Color, Color), row: u16) -> Row {
    let mut painted = true;
    let cells = (0..frame.cols)
        .map(|col| {
            let index = usize::from(row) * usize::from(frame.cols) + usize::from(col);
            let cell = frame.cell(row, col)?;
            let metadata = frame
                .buffer
                .metadata
                .get(index)
                .copied()
                .unwrap_or_default();
            let background = cell_colors(cell, metadata, frame, theme, defaults).background;
            let own = (background != defaults.1).then_some(background);
            painted &= own.is_some() && !powerline(frame.cell_text(row, col));
            own
        })
        .collect();
    Row { cells, painted }
}

/// The padding's colours for `frame` under `mode`.
pub(crate) fn edges(frame: &GridFrame, theme: &Theme<Color>, mode: PaddingColor) -> Edges {
    let mut edges = Edges::default();
    if mode == PaddingColor::Off || frame.rows == 0 || frame.cols == 0 {
        return edges;
    }
    let defaults = default_colors(frame, theme);
    for at in 0..frame.rows {
        let cells = row(frame, theme, defaults, at);
        if mode == PaddingColor::Always || cells.painted {
            edges.extend(at, frame.rows - 1, &cells.cells);
        }
    }
    edges
}

impl Edges {
    /// Row `at` of `last + 1` extends: its end cells to the sides, and
    /// every cell to the top or bottom when it is the first or last row.
    fn extend(&mut self, at: u16, last: u16, cells: &[Option<Color>]) {
        if let Some(Some(color)) = cells.first() {
            push(&mut self.left, at, *color);
        }
        if let Some(Some(color)) = cells.last() {
            push(&mut self.right, at, *color);
        }
        if at == 0 {
            along(&mut self.top, cells);
        }
        if at == last {
            along(&mut self.bottom, cells);
        }
    }
}

/// Every painted cell of a row into `spans`, by column.
fn along(spans: &mut Vec<Span>, cells: &[Option<Color>]) {
    for (col, cell) in (0u16..).zip(cells) {
        if let Some(color) = cell {
            push(spans, col, *color);
        }
    }
}

/// Where a span lies across an edge `cells` long, `cell` points each,
/// after `pad` points of padding: its start and its length, `None` running
/// to the far side; a span at either end also covers the corner there.
fn across(
    span: &Span,
    cells: u16,
    cell: f32,
    pad: f32,
    corner: (bool, bool),
) -> (f32, Option<f32>) {
    let at = |n: u16| pad + f32::from(n) * cell;
    let start = if span.start == 0 && corner.0 {
        0.0
    } else {
        at(span.start)
    };
    let length = (span.end < cells || !corner.1).then(|| at(span.end) - start);
    (start, length)
}

/// A strip at `x`, `y` in the padding box, `w` wide and `h` tall, or
/// running to the box's right or bottom edge where `None`.
fn strip(x: f32, y: f32, (w, h): (Option<f32>, Option<f32>), color: Color) -> El {
    let to_edge = |size: Option<f32>| size.is_none().then_some(0.0);
    let mut strip = el().pin(Some(x), Some(y), to_edge(w), to_edge(h));
    if let Some(w) = w {
        strip = strip.w(w);
    }
    if let Some(h) = h {
        strip = strip.h(h);
    }
    // A program's background lands with its rows: a strip comes, goes and
    // changes color in the frame its output does, never fading or sliding.
    strip
        .fill(color)
        .motion(rune::Spring::NONE)
        .transition(rune::Transition::none())
        .motion_intent(rune::MotionIntent::CUT)
}

/// `edges` as strips over a pane's padding box, which is `pad` points
/// around a grid of `cols` by `rows` cells and runs to the pane's edges:
/// the bottom and right strips also cover what whole cells leave over.
fn strips(edges: &Edges, m: &Metrics, (cols, rows): (u16, u16), pad: f32) -> El {
    let below = pad + f32::from(rows) * m.cell_h;
    let beside = pad + f32::from(cols) * m.cell_w;
    // The top and left padding is nothing on a phone, edge to edge.
    let near = pad > 0.0;
    let mut out: Vec<El> = Vec::new();
    for span in &edges.top {
        let (x, w) = across(span, cols, m.cell_w, pad, (true, true));
        out.extend(near.then(|| strip(x, 0.0, (w, Some(pad)), span.color)));
    }
    for span in &edges.bottom {
        let (x, w) = across(span, cols, m.cell_w, pad, (true, true));
        out.push(strip(x, below, (w, None), span.color));
    }
    // A side's first and last rows take the corners the top and bottom
    // leave.
    let corners = (edges.top.is_empty(), edges.bottom.is_empty());
    for span in &edges.left {
        let (y, h) = across(span, rows, m.cell_h, pad, corners);
        out.extend(near.then(|| strip(0.0, y, (Some(pad), h), span.color)));
    }
    for span in &edges.right {
        let (y, h) = across(span, rows, m.cell_h, pad, corners);
        out.push(strip(beside, y, (None, h), span.color));
    }
    // The box is the pane's own padding: it moves and resizes with the
    // pane, and only the strips in it follow the program's output.
    el().pin(Some(0.0), Some(0.0), Some(0.0), Some(0.0))
        .inert()
        .a11y_hidden()
        .children(out)
}

/// The pane's padding in `frame`'s edge colors under `mode`, drawn under
/// the grid; rebuilt only when the frame or what colors it changes.
pub(crate) fn padding(
    frame: &GridFrame,
    metrics: &Metrics,
    ink: Ink,
    mode: PaddingColor,
    pad: f32,
) -> El {
    let version = (
        std::ptr::from_ref(frame) as usize,
        (frame.generation, frame.stream_id, frame.bootstrap_id),
        frame.last_seq,
        metrics.key(),
        ink.key(),
        (mode, pad.to_bits()),
    );
    memo(format!("padding-{}", frame.terminal_id), version, || {
        let edges = edges(frame, &ink.theme(), mode);
        strips(&edges, metrics, (frame.cols, frame.rows), pad)
    })
}

#[cfg(test)]
mod tests;
