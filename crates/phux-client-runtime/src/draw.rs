//! How a [`GridFrame`] paints, for any UI toolkit (feature `engine`).
//!
//! The rules every renderer needs and none of them should rediscover: which
//! colour a cell takes after defaults, theme, inverse video and selection;
//! which face; whether it shows at all; where the cursor is and how it looks;
//! which block elements are cell coverage rather than font ink. They are
//! generic over the renderer's colour type `C`, so a renderer gets exactly
//! the colours it would have computed itself.
//!
//! [`DrawList::build`] applies them to a whole frame and returns plain
//! rectangles-and-text in cell coordinates: background runs, text runs,
//! block cells, decorations and the cursor. A toolkit that can fill a
//! rectangle and draw a string at a point can paint a terminal from it.
//! Paint in this order: the default background, `backgrounds`, a
//! [`CursorPaint::solid`] cursor, `texts`, `blocks`, `decorations`, then any
//! other cursor. A faint item paints at half alpha. [`boxes`] turns drawn
//! characters and block cells into device-pixel pieces, and [`underline`]
//! turns decorations into device-pixel marks at a face's own lines.

use phux_client_core::grid::{
    CELL_BLINK, CELL_BOLD, CELL_FAINT, CELL_INVERSE, CELL_INVISIBLE, CELL_ITALIC, CELL_SELECTED,
    COLOR_KIND_DEFAULT, COLOR_KIND_PALETTE,
};

use crate::publication::{Cell, CellMetadata, CursorStyle, CursorWidth, GridFrame, Rgb};

pub mod boxes;
pub mod legible;
mod list;
pub mod underline;

pub use legible::Legible;
pub use list::{BackgroundRun, BlockCell, Decoration, DrawList, TextRun};

/// A renderer's colours. `None` defaults take the frame's own.
#[derive(Clone, Copy, Debug)]
pub struct Theme<C> {
    /// Default foreground; the frame's when `None`.
    pub foreground: Option<C>,
    /// Default background; the frame's when `None`.
    pub background: Option<C>,
    /// Cursor colour; the frame's cursor colour, else the foreground.
    pub cursor: Option<C>,
    /// The 16 ANSI slots, when the theme names them.
    pub ansi: Option<[C; 16]>,
    /// Selected text.
    pub selection_foreground: C,
    /// Selected cells.
    pub selection_background: C,
    /// The renderer's colour for an RGB the frame carries.
    pub rgb: fn(Rgb) -> C,
    /// Bold text in palette colours 0-7 paints with 8-15 (xterm's
    /// `boldColors`, Ghostty's `bold-color = bright`). Direct RGB never
    /// brightens.
    pub bold_is_bright: bool,
    /// Bold text in the default foreground paints in this colour.
    pub bold: Option<C>,
    /// A minimum contrast for glyphs on their background; `None` paints
    /// exactly what the program asked for.
    pub legible: Option<Legible<C>>,
}

impl Theme<Rgb> {
    /// The frame's own colours, with `selection` as `(foreground, background)`.
    #[cfg(test)]
    #[must_use]
    pub(crate) fn frame_colors(selection: (Rgb, Rgb)) -> Self {
        Self {
            foreground: None,
            background: None,
            cursor: None,
            ansi: None,
            selection_foreground: selection.0,
            selection_background: selection.1,
            rgb: |color| color,
            bold_is_bright: false,
            bold: None,
            legible: None,
        }
    }
}

/// What the renderer currently shows: focus and the blink phase.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Visibility {
    /// The terminal has keyboard focus: a block cursor is solid.
    pub focused: bool,
    /// The renderer shows a cursor at all.
    pub cursor_visible: bool,
    /// The blink phase is on: blinking cells and cursors show.
    pub blink_visible: bool,
    /// A shape the person chose for a focused cursor, over the one the
    /// program asked for; `None` keeps the program's.
    pub cursor_style: Option<CursorStyle>,
}

impl Default for Visibility {
    fn default() -> Self {
        Self {
            focused: true,
            cursor_visible: true,
            blink_visible: true,
            cursor_style: None,
        }
    }
}

/// One cell's colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellColors<C> {
    /// Glyph colour.
    pub foreground: C,
    /// Cell background.
    pub background: C,
    /// Underline colour.
    pub underline: C,
    /// SGR 2: paint glyphs and decorations at half alpha.
    pub faint: bool,
}

/// The default `(foreground, background)` for `frame`. An application's own
/// defaults (OSC 10/11) win over the theme, and DECSCNM swaps the theme's.
#[must_use]
pub fn default_colors<C: Copy>(frame: &GridFrame, theme: &Theme<C>) -> (C, C) {
    let (foreground, background) = if frame.colors.reversed {
        (theme.background, theme.foreground)
    } else {
        (theme.foreground, theme.background)
    };
    (
        if frame.colors.has_foreground {
            (theme.rgb)(frame.colors.foreground)
        } else {
            foreground.unwrap_or_else(|| (theme.rgb)(frame.colors.foreground))
        },
        if frame.colors.has_background {
            (theme.rgb)(frame.colors.background)
        } else {
            background.unwrap_or_else(|| (theme.rgb)(frame.colors.background))
        },
    )
}

/// The theme's colour for one of the 16 ANSI slots, when a theme names them.
fn ansi<C: Copy>(theme: &Theme<C>, index: usize) -> Option<C> {
    theme.ansi.as_ref()?.get(index).copied()
}

/// A non-default colour by its provenance. A palette index takes the
/// theme's colour for an ANSI slot and paints anything else exactly as
/// resolved. Only direct RGB is matched against the frame's 16 ANSI
/// entries: a synthesized snapshot replays indexed viewport colours as RGB,
/// so an ANSI-equal RGB was most likely that slot.
fn themed<C: Copy>(frame: &GridFrame, theme: &Theme<C>, kind: u8, index: u8, color: Rgb) -> C {
    if kind == COLOR_KIND_PALETTE {
        return ansi(theme, usize::from(index)).unwrap_or_else(|| (theme.rgb)(color));
    }
    if theme.ansi.is_some()
        && let Some(index) = frame.colors.palette[..16]
            .iter()
            .position(|entry| *entry == color)
        && let Some(themed) = ansi(theme, index)
    {
        return themed;
    }
    (theme.rgb)(color)
}

/// One cell's colours; `defaults` is [`default_colors`] for this frame and
/// theme. Bold takes the theme's bold colours first, inverse swaps, then
/// selection replaces both.
#[must_use]
pub fn cell_colors<C: Copy>(
    cell: &Cell,
    metadata: CellMetadata,
    frame: &GridFrame,
    theme: &Theme<C>,
    defaults: (C, C),
) -> CellColors<C> {
    let bold = cell.flags & CELL_BOLD != 0;
    let mut foreground = if metadata.foreground_kind == COLOR_KIND_DEFAULT {
        theme
            .bold
            .filter(|_| bold && !frame.colors.reversed)
            .unwrap_or(defaults.0)
    } else {
        let index = metadata.foreground_palette_index;
        let (index, color) = if bold
            && theme.bold_is_bright
            && metadata.foreground_kind == COLOR_KIND_PALETTE
            && index < 8
        {
            (index + 8, frame.colors.palette[usize::from(index + 8)])
        } else {
            let color = rgb(cell.foreground_r, cell.foreground_g, cell.foreground_b);
            (index, color)
        };
        themed(frame, theme, metadata.foreground_kind, index, color)
    };
    let mut background = if metadata.background_kind == COLOR_KIND_DEFAULT {
        defaults.1
    } else {
        themed(
            frame,
            theme,
            metadata.background_kind,
            metadata.background_palette_index,
            rgb(cell.background_r, cell.background_g, cell.background_b),
        )
    };
    if cell.flags & CELL_INVERSE != 0 {
        std::mem::swap(&mut foreground, &mut background);
    }
    if cell.flags & CELL_SELECTED != 0 {
        foreground = theme.selection_foreground;
        background = theme.selection_background;
    }
    let underline = if metadata.underline_kind == COLOR_KIND_DEFAULT {
        foreground
    } else {
        themed(
            frame,
            theme,
            metadata.underline_kind,
            metadata.underline_palette_index,
            rgb(cell.underline_r, cell.underline_g, cell.underline_b),
        )
    };
    CellColors {
        foreground,
        background,
        underline,
        faint: cell.flags & CELL_FAINT != 0,
    }
}

const fn rgb(r: u8, g: u8, b: u8) -> Rgb {
    Rgb { r, g, b }
}

/// A cell's font face.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Face {
    /// SGR 1.
    pub bold: bool,
    /// SGR 3.
    pub italic: bool,
}

impl Face {
    /// The face `cell` asks for.
    #[must_use]
    pub const fn of(cell: &Cell) -> Self {
        Self {
            bold: cell.flags & CELL_BOLD != 0,
            italic: cell.flags & CELL_ITALIC != 0,
        }
    }

    /// Bit 0 bold, bit 1 italic: an index into four faces.
    #[must_use]
    pub const fn index(self) -> usize {
        self.bold as usize | (self.italic as usize) << 1
    }
}

/// Whether `cell` paints no glyph: invisible, or blinking in its off phase.
#[must_use]
pub const fn hidden(cell: &Cell, visibility: Visibility) -> bool {
    cell.flags & CELL_INVISIBLE != 0 || (cell.flags & CELL_BLINK != 0 && !visibility.blink_visible)
}

/// Whether the cursor shows this frame.
#[must_use]
pub const fn cursor_visible(frame: &GridFrame, visibility: Visibility) -> bool {
    frame.cursor.visible
        && visibility.cursor_visible
        && (!frame.cursor.blinking || visibility.blink_visible)
}

/// The cursor's colour: the theme's, else the application's, else the
/// default foreground.
#[must_use]
pub(crate) fn cursor_color<C: Copy>(frame: &GridFrame, theme: &Theme<C>) -> C {
    theme
        .cursor
        .or_else(|| frame.colors.cursor.map(theme.rgb))
        .unwrap_or_else(|| default_colors(frame, theme).0)
}

/// The cursor's `(row, col)`. A cursor on a wide character's tail reports
/// the head.
#[must_use]
pub(crate) const fn cursor_head(frame: &GridFrame) -> (u16, u16) {
    let tail = matches!(frame.cursor.width, CursorWidth::WideTail) as u16;
    (frame.cursor.row, frame.cursor.col.saturating_sub(tail))
}

/// The painted cursor as `(row, col, width)`.
#[must_use]
pub(crate) const fn cursor_span(frame: &GridFrame) -> (u16, u16, u16) {
    let (row, col) = cursor_head(frame);
    let width = if frame.cursor.width.is_wide() { 2 } else { 1 };
    (row, col, width)
}

/// The cursor to paint this frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CursorPaint<C> {
    /// Row.
    pub row: u16,
    /// Column of its first cell.
    pub col: u16,
    /// Cells it covers: 2 on a wide character.
    pub width: u16,
    /// Shape. An unfocused terminal's cursor is [`CursorStyle::BlockHollow`].
    pub style: CursorStyle,
    /// Colour.
    pub color: C,
    /// Painted under the glyphs, which take the cell's background.
    pub solid: bool,
}

/// The cursor this frame paints, if any.
#[must_use]
pub fn cursor<C: Copy>(
    frame: &GridFrame,
    theme: &Theme<C>,
    visibility: Visibility,
) -> Option<CursorPaint<C>> {
    if !cursor_visible(frame, visibility) {
        return None;
    }
    let (row, col, width) = cursor_span(frame);
    let style = if visibility.focused {
        visibility.cursor_style.unwrap_or(frame.cursor.style)
    } else {
        CursorStyle::BlockHollow
    };
    Some(CursorPaint {
        row,
        col,
        width,
        style,
        color: cursor_color(frame, theme),
        solid: style == CursorStyle::Block,
    })
}

/// One filled part of a cell, in eighths of its width and height from its
/// top-left corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockRegion {
    /// Left edge.
    pub x: u8,
    /// Top edge.
    pub y: u8,
    /// Width.
    pub width: u8,
    /// Height.
    pub height: u8,
}

/// A region literal, which a `&'static` table can borrow.
macro_rules! region {
    ($x:expr, $y:expr, $width:expr, $height:expr) => {
        BlockRegion {
            x: $x,
            y: $y,
            width: $width,
            height: $height,
        }
    };
}

/// Solid Unicode blocks describe cell coverage, not font ink. Drawing them
/// from the cell edges avoids font side bearings and line-height gaps in
/// terminal UIs that use half blocks for smooth panels.
#[must_use]
pub fn block_regions(text: &[u8]) -> Option<&'static [BlockRegion]> {
    Some(match std::str::from_utf8(text).ok()? {
        "▀" => &[region!(0, 0, 8, 4)],
        "▁" => &[region!(0, 7, 8, 1)],
        "▂" => &[region!(0, 6, 8, 2)],
        "▃" => &[region!(0, 5, 8, 3)],
        "▄" => &[region!(0, 4, 8, 4)],
        "▅" => &[region!(0, 3, 8, 5)],
        "▆" => &[region!(0, 2, 8, 6)],
        "▇" => &[region!(0, 1, 8, 7)],
        "█" => &[region!(0, 0, 8, 8)],
        "▉" => &[region!(0, 0, 7, 8)],
        "▊" => &[region!(0, 0, 6, 8)],
        "▋" => &[region!(0, 0, 5, 8)],
        "▌" => &[region!(0, 0, 4, 8)],
        "▍" => &[region!(0, 0, 3, 8)],
        "▎" => &[region!(0, 0, 2, 8)],
        "▏" => &[region!(0, 0, 1, 8)],
        "▐" => &[region!(4, 0, 4, 8)],
        "▔" => &[region!(0, 0, 8, 1)],
        "▕" => &[region!(7, 0, 1, 8)],
        "▖" => &[region!(0, 4, 4, 4)],
        "▗" => &[region!(4, 4, 4, 4)],
        "▘" => &[region!(0, 0, 4, 4)],
        "▙" => &[region!(0, 0, 4, 8), region!(4, 4, 4, 4)],
        "▚" => &[region!(0, 0, 4, 4), region!(4, 4, 4, 4)],
        "▛" => &[region!(0, 0, 8, 4), region!(0, 4, 4, 4)],
        "▜" => &[region!(0, 0, 8, 4), region!(4, 4, 4, 4)],
        "▝" => &[region!(4, 0, 4, 4)],
        "▞" => &[region!(4, 0, 4, 4), region!(0, 4, 4, 4)],
        "▟" => &[region!(4, 0, 4, 8), region!(0, 4, 4, 4)],
        _ => return None,
    })
}

/// libghostty's underline styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Underline {
    /// SGR 4.
    Single,
    /// SGR 21 / 4:2.
    Double,
    /// 4:3.
    Curly,
    /// 4:4.
    Dotted,
    /// 4:5.
    Dashed,
}

impl Underline {
    /// The style `cell` carries, if any.
    #[must_use]
    pub const fn of(cell: &Cell) -> Option<Self> {
        Some(match cell.underline {
            1 => Self::Single,
            2 => Self::Double,
            3 => Self::Curly,
            4 => Self::Dotted,
            5 => Self::Dashed,
            _ => return None,
        })
    }
}

/// A line drawn across cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecorationKind {
    /// Below the text.
    Underline(Underline),
    /// Through the text, a little below the cell's middle.
    Strikethrough,
    /// Along the cell's top edge.
    Overline,
}

#[cfg(test)]
mod tests;
