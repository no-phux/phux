//! The walk from libghostty's row and cell iterators to [`Cell`] records.

use libghostty_vt::Terminal;
use libghostty_vt::point::{Coordinate as PointCoordinate, Point};
use libghostty_vt::render::{CellIterator, Colors, RowIteration, RowIterator, Snapshot};
use libghostty_vt::{
    color::Rgb as RgbColor,
    style::{Id as StyleId, Style, StyleColor},
    value::MultiSource as _,
};
use libghostty_vt::{
    grid_ref::GridRef,
    screen::{Cell as RawCell, CellContentTag, CellSemanticContent, CellWide, keys},
};

use super::{
    CELL_BLINK, CELL_BOLD, CELL_FAINT, CELL_HYPERLINK, CELL_INVERSE, CELL_INVISIBLE, CELL_ITALIC,
    CELL_OVERLINE, CELL_PROTECTED, CELL_SELECTED, CELL_STRIKETHROUGH, COLOR_KIND_DEFAULT,
    COLOR_KIND_PALETTE, COLOR_KIND_RGB, Cell, CellMetadata, GridBuffer, GridError,
};

const NO_HYPERLINK: (u32, u32) = (0, 0);

/// Inputs that stay fixed for every cell of one projection.
pub(super) struct CellContext<'a> {
    pub terminal: &'a Terminal<'static>,
    pub colors: &'a Colors,
}

/// Reusable per-cell scratch so flattening allocates at most once per grapheme
/// cluster and once per hyperlink URI longer than the current buffer.
pub(super) struct CellScratch {
    graphemes: String,
    cluster: Vec<char>,
    hyperlink: Vec<u8>,
}

impl CellScratch {
    pub(super) fn new() -> Self {
        Self {
            graphemes: String::new(),
            cluster: vec!['\0'; 8],
            hyperlink: vec![0_u8; 64],
        }
    }
}

/// Walk libghostty's row and cell iterators, appending one record per
/// viewport cell in row-major order.
pub(super) fn fill_grid_cells(
    rows: &mut RowIterator<'static>,
    cells: &mut CellIterator<'static>,
    snapshot: &Snapshot<'static, '_>,
    context: &CellContext<'_>,
    buffer: &mut GridBuffer,
    scratch: &mut CellScratch,
) -> Result<(), GridError> {
    let viewport_rows = i32::from(snapshot.rows()?);
    let mut row_iter = rows.update(snapshot)?;
    while let Some(row) = row_iter.next() {
        let y = row.viewport_y()?;
        if !(0..viewport_rows).contains(&y) {
            continue;
        }
        fill_viewport_row(row, cells, y.cast_unsigned(), context, buffer, scratch)?;
    }
    Ok(())
}

fn fill_viewport_row(
    row: &RowIteration<'static, '_>,
    cells: &mut CellIterator<'static>,
    y: u32,
    context: &CellContext<'_>,
    buffer: &mut GridBuffer,
    scratch: &mut CellScratch,
) -> Result<(), GridError> {
    // Preserve damage before cleaning the cached row for the next frame.
    buffer.row_dirty.push(row.dirty()?);
    row.set_dirty(false)?;
    buffer.row_wrapped.push(row.raw_row()?.is_wrapped()?);
    let selected = row.selection()?;
    let mut cells = cells.update(row)?;
    // Most cells are as their neighbor, and a call into the engine for each
    // property of each cell is most of the cost of a frame.
    let mut last: Option<(RawCell, RawFacts)> = None;
    let mut style = (None, Style::default());
    for (x, raw) in (0_u16..).zip(row.cells_raw()?) {
        let facts = match last {
            Some((same, facts)) if same == raw => facts,
            _ => RawFacts::read(raw)?,
        };
        last = Some((raw, facts));
        if style.0 != Some(facts.style) {
            cells.select(x)?;
            style = (Some(facts.style), cells.style()?);
        }
        let start = buffer.utf8.len();
        match facts.tag {
            CellContentTag::Codepoint => push_scalar(&mut buffer.utf8, facts.scalar),
            CellContentTag::CodepointGrapheme => {
                cells.select(x)?;
                cells.graphemes_utf8(&mut scratch.graphemes)?;
                buffer.utf8.extend_from_slice(scratch.graphemes.as_bytes());
            }
            CellContentTag::BgColorPalette | CellContentTag::BgColorRgb => {}
        }
        let text = (start, buffer.utf8.len() - start);
        let hyperlink = if facts.hyperlink {
            let at = Point::Viewport(PointCoordinate { x, y });
            let reference = context.terminal.grid_ref(at)?;
            append_hyperlink_uri(&reference, &mut buffer.utf8, &mut scratch.hyperlink)?
        } else {
            NO_HYPERLINK
        };
        let selected = selected.is_some_and(|run| (run.start_x..=run.end_x).contains(&x));
        let (record, metadata) = cell_record(
            raw,
            facts,
            style.1,
            text,
            hyperlink,
            selected,
            context.colors,
        )?;
        buffer.metadata.push(metadata);
        buffer.cells.push(record);
    }
    Ok(())
}

/// What a raw cell says by itself, read in one call.
#[derive(Clone, Copy)]
struct RawFacts {
    tag: CellContentTag,
    scalar: char,
    wide: CellWide,
    semantic: CellSemanticContent,
    style: StyleId,
    hyperlink: bool,
    protected: bool,
}

impl RawFacts {
    fn read(raw: RawCell) -> Result<Self, GridError> {
        let (tag, scalar, wide, semantic, style, hyperlink, protected) =
            raw.get_multi::<(
                keys::ContentTag,
                keys::Codepoint,
                keys::Wide,
                keys::SemanticContent,
                keys::StyleId,
                keys::HasHyperlink,
                keys::Protected,
            )>(Default::default())?;
        let missing = || GridError::Engine(libghostty_vt::Error::InvalidValue);
        Ok(Self {
            tag: tag.ok_or_else(missing)?,
            scalar: scalar.ok_or_else(missing)?,
            wide: wide.ok_or_else(missing)?,
            semantic: semantic.ok_or_else(missing)?,
            style: style.ok_or_else(missing)?,
            hyperlink: hyperlink.ok_or_else(missing)?,
            protected: protected.ok_or_else(missing)?,
        })
    }
}

/// Append a cell's only scalar; an empty cell has none.
fn push_scalar(utf8: &mut Vec<u8>, scalar: char) {
    if scalar != '\0' {
        let mut encoded = [0_u8; 4];
        utf8.extend_from_slice(scalar.encode_utf8(&mut encoded).as_bytes());
    }
}

/// Resolve one cell's colors and flags into its record and provenance. The
/// text and hyperlink spans already sit in the arena.
fn cell_record(
    raw: RawCell,
    facts: RawFacts,
    style: Style,
    (start, cell_utf8_len): (usize, usize),
    (hyperlink_offset, hyperlink_len): (u32, u32),
    selected: bool,
    colors: &Colors,
) -> Result<(Cell, CellMetadata), GridError> {
    let fg = resolve_color(style.fg_color, colors.foreground, &colors.palette);
    let bg = cell_background(raw, facts.tag, style, colors)?;
    let underline_color = resolve_color(style.underline_color, fg, &colors.palette);
    let flags = cell_flags(style, selected, facts);
    let record = Cell {
        utf8_offset: u32::try_from(start)
            .map_err(|_| GridError::Overflow("cell UTF-8 arena offset exceeds u32"))?,
        utf8_len: u16::try_from(cell_utf8_len)
            .map_err(|_| GridError::Overflow("cell grapheme length exceeds u16"))?,
        hyperlink_offset,
        hyperlink_len,
        content_tag: facts.tag as u16,
        wide: facts.wide as u8,
        semantic_content: facts.semantic as u8,
        flags,
        foreground_r: fg.r,
        foreground_g: fg.g,
        foreground_b: fg.b,
        background_r: bg.r,
        background_g: bg.g,
        background_b: bg.b,
        underline: style.underline as u8,
        underline_r: underline_color.r,
        underline_g: underline_color.g,
        underline_b: underline_color.b,
        reserved: 0,
    };
    Ok((record, cell_metadata(raw, style, facts.tag)?))
}

/// Append screen row `y` (history plus active area) to `buffer.fringe`,
/// `cols` cells sharing the viewport's UTF-8 arena. The render state covers
/// only the viewport, so this walks grid references; selection is not
/// reported for the row.
pub(super) fn fill_fringe_row(
    context: &CellContext<'_>,
    y: u32,
    cols: u16,
    scratch: &mut CellScratch,
    buffer: &mut GridBuffer,
) -> Result<(), GridError> {
    for x in 0..cols {
        let reference = context
            .terminal
            .grid_ref(Point::Screen(PointCoordinate { x, y }))?;
        let raw = reference.cell()?;
        let style = reference.style()?;
        let facts = RawFacts::read(raw)?;
        let start = buffer.utf8.len();
        match facts.tag {
            CellContentTag::Codepoint => push_scalar(&mut buffer.utf8, facts.scalar),
            CellContentTag::CodepointGrapheme => {
                let len = loop {
                    match reference.graphemes(&mut scratch.cluster) {
                        Ok(len) => break len,
                        Err(libghostty_vt::Error::OutOfSpace { required })
                            if required > scratch.cluster.len() =>
                        {
                            scratch.cluster.resize(required, '\0');
                        }
                        Err(error) => return Err(error.into()),
                    }
                };
                for ch in &scratch.cluster[..len] {
                    push_scalar(&mut buffer.utf8, *ch);
                }
            }
            CellContentTag::BgColorPalette | CellContentTag::BgColorRgb => {}
        }
        let text = (start, buffer.utf8.len() - start);
        let hyperlink = if facts.hyperlink {
            append_hyperlink_uri(&reference, &mut buffer.utf8, &mut scratch.hyperlink)?
        } else {
            NO_HYPERLINK
        };
        let (record, metadata) =
            cell_record(raw, facts, style, text, hyperlink, false, context.colors)?;
        buffer.fringe.push(record);
        buffer.fringe_metadata.push(metadata);
    }
    Ok(())
}

/// Copy a cell's hyperlink URI into the shared UTF-8 arena, growing the scratch
/// buffer until libghostty reports the whole URI fits, and return its
/// (offset, length) within that arena.
fn append_hyperlink_uri(
    reference: &GridRef<'_>,
    utf8: &mut Vec<u8>,
    scratch: &mut Vec<u8>,
) -> Result<(u32, u32), GridError> {
    let len = loop {
        match reference.hyperlink_uri(scratch) {
            Ok(len) => break len,
            Err(libghostty_vt::Error::OutOfSpace { required }) if required > scratch.len() => {
                scratch.resize(required, 0);
            }
            Err(error) => return Err(error.into()),
        }
    };
    let offset = u32::try_from(utf8.len())
        .map_err(|_| GridError::Overflow("cell UTF-8 arena offset exceeds u32"))?;
    utf8.extend_from_slice(&scratch[..len]);
    Ok((
        offset,
        u32::try_from(len).map_err(|_| GridError::Overflow("hyperlink URI length exceeds u32"))?,
    ))
}

/// Resolve a cell's background: an explicit palette or RGB background content
/// tag overrides whatever the cell's style asked for.
fn cell_background(
    raw: RawCell,
    content_tag: CellContentTag,
    style: Style,
    colors: &Colors,
) -> Result<RgbColor, GridError> {
    Ok(match content_tag {
        CellContentTag::BgColorPalette => colors.palette[usize::from(raw.bg_color_palette()?.0)],
        CellContentTag::BgColorRgb => raw.bg_rgb_color()?,
        CellContentTag::Codepoint | CellContentTag::CodepointGrapheme => {
            resolve_color(style.bg_color, colors.background, &colors.palette)
        }
    })
}

fn resolve_color(color: StyleColor, fallback: RgbColor, palette: &[RgbColor; 256]) -> RgbColor {
    match color {
        StyleColor::None => fallback,
        StyleColor::Palette(index) => palette[usize::from(index.0)],
        StyleColor::Rgb(rgb) => rgb,
    }
}

/// Fold a cell's SGR attributes together with its selection, protection and
/// hyperlink state into the flag word.
const fn cell_flags(style: Style, selected: bool, facts: RawFacts) -> u32 {
    let mut flags = style_flags(style);
    if selected {
        flags |= CELL_SELECTED;
    }
    if facts.protected {
        flags |= CELL_PROTECTED;
    }
    if facts.hyperlink {
        flags |= CELL_HYPERLINK;
    }
    flags
}

/// The SGR attribute bits of the flag word.
const fn style_flags(style: Style) -> u32 {
    let mut flags = 0;
    if style.bold {
        flags |= CELL_BOLD;
    }
    if style.italic {
        flags |= CELL_ITALIC;
    }
    if style.faint {
        flags |= CELL_FAINT;
    }
    if style.blink {
        flags |= CELL_BLINK;
    }
    if style.inverse {
        flags |= CELL_INVERSE;
    }
    if style.invisible {
        flags |= CELL_INVISIBLE;
    }
    if style.strikethrough {
        flags |= CELL_STRIKETHROUGH;
    }
    if style.overline {
        flags |= CELL_OVERLINE;
    }
    flags
}

/// The provenance record for one cell's style and content tag.
fn cell_metadata(
    raw: RawCell,
    style: Style,
    content: CellContentTag,
) -> Result<CellMetadata, GridError> {
    let (foreground_kind, foreground_palette_index) = color_kind(style.fg_color);
    let (underline_kind, underline_palette_index) = color_kind(style.underline_color);
    let (background_kind, background_palette_index) = match content {
        CellContentTag::BgColorPalette => (COLOR_KIND_PALETTE, raw.bg_color_palette()?.0),
        CellContentTag::BgColorRgb => (COLOR_KIND_RGB, 0),
        CellContentTag::Codepoint | CellContentTag::CodepointGrapheme => color_kind(style.bg_color),
    };
    Ok(CellMetadata {
        foreground_kind,
        foreground_palette_index,
        underline_kind,
        underline_palette_index,
        background_kind,
        background_palette_index,
    })
}

/// A style color's `COLOR_KIND_*` and palette index.
const fn color_kind(color: StyleColor) -> (u8, u8) {
    match color {
        StyleColor::None => (COLOR_KIND_DEFAULT, 0),
        StyleColor::Palette(index) => (COLOR_KIND_PALETTE, index.0),
        StyleColor::Rgb(_) => (COLOR_KIND_RGB, 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn underline_color_falls_back_to_resolved_cell_foreground() {
        let palette = [RgbColor { r: 0, g: 0, b: 0 }; 256];
        let cell_foreground = RgbColor {
            r: 0x12,
            g: 0x34,
            b: 0x56,
        };
        assert_eq!(
            resolve_color(StyleColor::None, cell_foreground, &palette),
            cell_foreground
        );
        let explicit = RgbColor {
            r: 0x65,
            g: 0x43,
            b: 0x21,
        };
        assert_eq!(
            resolve_color(StyleColor::Rgb(explicit), cell_foreground, &palette),
            explicit
        );
    }
}
