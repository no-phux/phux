//! The cursor's shape, and a blinking cursor that fades rather than
//! flips, as the Mac's text cursor does. The cursor is drawn over the grid
//! instead of in it, with the glyph a solid block shows under it, so focus
//! moving (solid to hollow) or the cursor moving rebuilds no grid row. One
//! the program asked to blink shows at the opacity `Desk::blink`
//! publishes: the blink needs no rebuild, and the fade runs on the tokens'
//! fade curve (a hard blink under Reduce Motion, `ui::motion::caret`).
//! Only text that blinks (SGR 5) is the grid's to blink, so only it
//! rebuilds the grid. A shape chosen in Settings (`[rune] cursor-style`)
//! and the theme's cursor text colour apply here alone, so changing them
//! rebuilds no row either.

use phux_client_core::grid::{CELL_BLINK, CELL_OVERLINE, CELL_STRIKETHROUGH};
use phux_client_runtime::draw::{
    BlockCell, CursorPaint, Decoration, DecorationKind, Face, TextRun, Underline, Visibility,
    block_regions, cell_colors, cursor, default_colors,
};
use phux_client_runtime::publication::{Cell, CursorStyle, GridFrame};
use rune::live::Binding;
use rune::{Color, El, el};

use super::{Ink, Metrics, glyphs};

/// The cursor's shape on its row: a bar or underline `thickness` points
/// (two pixels when `None`), its corners rounded when `rounded`.
fn cursor_shape(m: &Metrics, cursor: &CursorPaint<Color>, ink: Ink) -> El {
    let width = f32::from(cursor.width.max(1)) * m.cell_w;
    let x = f32::from(cursor.col) * m.cell_w;
    let thin = ink
        .cursor_thickness
        .unwrap_or(2.0 / m.scale)
        .min(width)
        .min(m.cell_h);
    let shape = match (cursor.solid, cursor.style) {
        (true, _) | (false, CursorStyle::Block) => el()
            .absolute(x, 0.0)
            .size(width, m.cell_h)
            .fill(cursor.color),
        (false, CursorStyle::Bar) => el()
            .absolute(x, 0.0)
            .size(thin, m.cell_h)
            .fill(cursor.color),
        (false, CursorStyle::Underline) => el()
            .absolute(x, m.cell_h - thin)
            .size(width, thin)
            .fill(cursor.color),
        (false, CursorStyle::BlockHollow) => el()
            .absolute(x, 0.0)
            .size(width, m.cell_h)
            .border(1.0 / m.scale, cursor.color),
    };
    // A bar or underline comes out a pill; a block rounds a quarter of
    // its short side, keeping its shape.
    let radius = match (cursor.solid, cursor.style) {
        (false, CursorStyle::Bar | CursorStyle::Underline) => thin / 2.0,
        _ => width.min(m.cell_h) / 4.0,
    };
    let shape = if ink.cursor_rounded {
        shape.radius(radius)
    } else {
        shape
    };
    shape.key("cursor")
}

/// The spring a smooth cursor (`[rune] cursor-smooth`) glides to its
/// next cell on: the press spring's, quick and without a bounce. `None`
/// when it is off or under Reduce Motion: the cursor jumps.
pub(crate) const fn glide(on: bool, t: &crate::ui::Tokens) -> Option<rune::Spring> {
    if on && !t.motion.reduced {
        Some(t.motion.press.enter)
    } else {
        None
    }
}

/// A cursor of `style` in `color` filling one cell box, as a pane would
/// draw it with `ink`'s thickness and corners: Settings' live sample.
pub(crate) fn sample_cursor(m: &Metrics, style: CursorStyle, color: Color, ink: Ink) -> El {
    let cursor = CursorPaint {
        row: 0,
        col: 0,
        width: 1,
        style,
        color,
        solid: false,
    };
    el().size(m.cell_w, m.cell_h)
        .a11y_hidden()
        .child(cursor_shape(m, &cursor, ink).key("sample-cursor"))
}

/// The blink phase `frame`'s grid draws in: `blink_on`'s when a cell
/// blinks, else always on, so the phase changes nothing the grid shows
/// (the cursor that blinks is the caret's, never the grid's).
pub(crate) fn blink_phase(frame: &GridFrame, blink_on: bool) -> bool {
    blink_on || !frame.buffer.cells.iter().any(|c| c.flags & CELL_BLINK != 0)
}

/// The underline, strikethrough and overline `cell` at `at` carries, in
/// `color`.
fn lines(cell: &Cell, (row, col): (u16, u16), color: Color, faint: bool) -> Vec<Decoration<Color>> {
    let underline = Underline::of(cell).map(DecorationKind::Underline);
    let strike = (cell.flags & CELL_STRIKETHROUGH != 0).then_some(DecorationKind::Strikethrough);
    let over = (cell.flags & CELL_OVERLINE != 0).then_some(DecorationKind::Overline);
    [underline, strike, over]
        .into_iter()
        .flatten()
        .map(|kind| Decoration {
            row,
            start: col,
            end: col + 1,
            kind,
            color,
            faint,
        })
        .collect()
}

/// Whether `frame`'s cursor blinks, fading with the caret's glow.
const fn fades(frame: &GridFrame) -> bool {
    frame.cursor.blinking && frame.cursor.visible
}

/// `frame`'s cursor over its grid, a blinking one at `glow`'s opacity, or
/// `None` when it is hidden. With `glide`, it moves to a new cell on that
/// curve instead of jumping there.
pub(crate) fn caret(
    frame: &GridFrame,
    focused: bool,
    m: &Metrics,
    ink: Ink,
    glow: Binding<f32>,
    glide: Option<rune::Spring>,
) -> Option<El> {
    let theme = ink.theme();
    let shown = Visibility {
        focused,
        cursor_visible: true,
        blink_visible: true,
        cursor_style: ink.cursor_style,
    };
    let cursor = cursor(frame, &theme, shown)?;
    let row = el()
        .key("caret")
        .absolute(0.0, f32::from(cursor.row) * m.cell_h)
        .size(f32::from(frame.cols) * m.cell_w, m.cell_h)
        .inert()
        .a11y_hidden()
        .transition(rune::Transition::none());
    let shape = cursor_shape(m, &cursor, ink);
    let row = match glide {
        // It glides between cells, row and column alike.
        Some(spring) => row.frame_motion(spring).child(shape.frame_motion(spring)),
        // It jumps with the cursor and comes and goes with it, as the
        // grid's rows do; only the blink fades.
        None => row.instant_changes().child(shape),
    };
    let row = if fades(frame) {
        row.live_opacity(glow)
    } else {
        row
    };
    if !cursor.solid {
        return Some(row);
    }
    // A solid block shows its glyph in the cell's own background, as the
    // grid draws it with the cursor in.
    let (r, c) = (cursor.row, cursor.col);
    let (Some(cell), Ok(content)) = (frame.cell(r, c), std::str::from_utf8(frame.cell_text(r, c)))
    else {
        return Some(row);
    };
    if content.trim().is_empty() {
        return Some(row);
    }
    let index = usize::from(r) * usize::from(frame.cols) + usize::from(c);
    let metadata = frame
        .buffer
        .metadata
        .get(index)
        .copied()
        .unwrap_or_default();
    let colors = cell_colors(cell, metadata, frame, &theme, default_colors(frame, &theme));
    // The glyph in the theme's cursor text colour (Ghostty's `cursor-text`),
    // else in the cell's background, as the grid draws it with the cursor in.
    let ink_color = ink
        .cursor_text
        .map_or(colors.background, crate::theme::color);
    // Its lines and block elements as the grid draws them, in the glyph's
    // colour: the block covers the grid's own.
    let lines = lines(cell, (r, c), ink_color, colors.faint);
    let row = row.children(lines.iter().map(|line| super::decoration(m, line)));
    let regions = block_regions(content.as_bytes()).filter(|_| cell.wide == 0);
    if let Some(regions) = regions {
        let block = BlockCell {
            row: r,
            col: c,
            regions,
            color: ink_color,
            faint: colors.faint,
        };
        return Some(row.child(super::block(m, &block)));
    }
    let single = cell.wide == 0 && content.chars().nth(1).is_none();
    let run = TextRun {
        row: r,
        col: c,
        cells: if cell.wide == 1 { 2 } else { 1 },
        text: 0..content.len(),
        face: Face::of(cell),
        color: ink_color,
        faint: colors.faint,
        lone: !single,
    };
    let mut marks = glyphs::Marks::new(m);
    marks.run(content, &run);
    Some(row.children(marks.into_els()))
}
