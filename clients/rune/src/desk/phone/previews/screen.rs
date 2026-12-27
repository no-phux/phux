//! A read-only `GET_SCREEN` answer (with its cells' styles) as a
//! [`GridFrame`], so the grid's own renderer draws it as it draws a live
//! terminal: the same faces, colours and theme.

use std::sync::Arc;

use phux_client_core::grid::{
    CELL_BLINK, CELL_BOLD, CELL_FAINT, CELL_INVERSE, CELL_INVISIBLE, CELL_ITALIC, CELL_OVERLINE,
    CELL_STRIKETHROUGH, COLOR_KIND_DEFAULT, COLOR_KIND_PALETTE, COLOR_KIND_RGB, Cell, CellMetadata,
    Cursor, GridBuffer, GridDamage,
};
use phux_client_runtime::publication::{FrameColors, GridFrame, Rgb, Scrollbar};
use phux_protocol::ids::ResourceId;

/// `GET_SCREEN`'s JSON, the parts a picture needs (`phux_core::screen`).
#[derive(serde::Deserialize)]
struct Screen {
    cols: u16,
    rows: u16,
    #[serde(default)]
    cursor: Option<CursorState>,
    lines: Vec<String>,
    #[serde(default)]
    cells: Option<Vec<CellInfo>>,
    #[serde(default)]
    soft_wrap: Option<SoftWrap>,
}

#[derive(serde::Deserialize)]
struct CursorState {
    x: u16,
    y: u16,
    visible: bool,
}

#[derive(serde::Deserialize)]
struct SoftWrap {
    #[serde(default)]
    lines: Vec<u32>,
}

#[derive(serde::Deserialize)]
struct CellInfo {
    col: u16,
    row: u16,
    style: Style,
}

#[derive(serde::Deserialize)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "SGR attributes, one flag each, as the wire spells them"
)]
struct Style {
    #[serde(default)]
    bold: bool,
    #[serde(default)]
    faint: bool,
    #[serde(default)]
    italic: bool,
    #[serde(default)]
    underline: bool,
    #[serde(default)]
    blink: bool,
    #[serde(default)]
    inverse: bool,
    #[serde(default)]
    invisible: bool,
    #[serde(default)]
    strikethrough: bool,
    #[serde(default)]
    overline: bool,
    #[serde(default)]
    fg: Color,
    #[serde(default)]
    bg: Color,
}

#[derive(serde::Deserialize, Default, Clone, Copy)]
#[serde(rename_all = "snake_case", tag = "kind")]
enum Color {
    #[default]
    Default,
    Palette {
        index: u8,
    },
    Rgb {
        r: u8,
        g: u8,
        b: u8,
    },
}

/// `json`, `GET_SCREEN`'s answer for `terminal`, as a frame against
/// `colors` (the palette its cells resolve by). `None` when it is not one.
pub(crate) fn screen_frame(
    json: &str,
    terminal: ResourceId,
    colors: FrameColors,
) -> Option<Arc<GridFrame>> {
    let screen: Screen = serde_json::from_str(json).ok()?;
    let (cols, rows) = (screen.cols.max(1), screen.rows.max(1));
    let size = usize::from(cols) * usize::from(rows);
    let mut buffer = GridBuffer {
        cells: vec![Cell::default(); size],
        metadata: vec![CellMetadata::default(); size],
        row_dirty: vec![true; usize::from(rows)],
        row_wrapped: vec![false; usize::from(rows)],
        ..GridBuffer::default()
    };
    for (row, line) in (0..rows).zip(&screen.lines) {
        place_line(
            &mut buffer,
            line,
            usize::from(row) * usize::from(cols),
            cols,
        );
    }
    let wrapped = screen.soft_wrap.map_or_else(Vec::new, |wrap| wrap.lines);
    for row in wrapped {
        if let Some(flag) = buffer.row_wrapped.get_mut(row as usize) {
            *flag = true;
        }
    }
    for info in screen.cells.unwrap_or_default() {
        if info.col < cols && info.row < rows {
            let at = usize::from(info.row) * usize::from(cols) + usize::from(info.col);
            style(&mut buffer, at, &info.style, &colors);
        }
    }
    let cursor = screen.cursor.filter(|c| c.x < cols && c.y < rows);
    Some(Arc::new(GridFrame {
        terminal_id: terminal,
        generation: 1,
        stream_id: 0,
        bootstrap_id: 0,
        last_seq: 0,
        cols,
        rows,
        cursor: Cursor {
            visible: cursor.as_ref().is_some_and(|c| c.visible),
            col: cursor.as_ref().map_or(0, |c| c.x),
            row: cursor.as_ref().map_or(0, |c| c.y),
            ..Cursor::default()
        },
        scrollbar: Scrollbar::default(),
        scrolled: 0,
        colors,
        images: Vec::new(),
        damage: GridDamage::default(),
        buffer,
    }))
}

/// One right-trimmed row's words into its cells from `start`: a wide
/// character takes two, a joining mark rides the one before.
fn place_line(buffer: &mut GridBuffer, line: &str, start: usize, cols: u16) {
    let mut col = 0u16;
    let mut last: Option<usize> = None;
    for ch in line.chars() {
        if joins(ch) {
            if let Some(at) = last {
                let cell = &mut buffer.cells[at];
                cell.utf8_len = cell.utf8_len.saturating_add(bytes(ch));
                push(&mut buffer.utf8, ch);
            }
            continue;
        }
        let width = if wide(ch) { 2 } else { 1 };
        if col + width > cols {
            break;
        }
        let at = start + usize::from(col);
        if ch == ' ' {
            last = None;
        } else {
            let cell = &mut buffer.cells[at];
            cell.utf8_offset = u32::try_from(buffer.utf8.len()).unwrap_or(u32::MAX);
            cell.utf8_len = bytes(ch);
            push(&mut buffer.utf8, ch);
            if width == 2 {
                cell.wide = 1;
                buffer.cells[at + 1].wide = 2;
            }
            last = Some(at);
        }
        col += width;
    }
}

fn push(utf8: &mut Vec<u8>, ch: char) {
    let mut bytes = [0; 4];
    utf8.extend_from_slice(ch.encode_utf8(&mut bytes).as_bytes());
}

/// A character's UTF-8 length: one to four.
fn bytes(ch: char) -> u16 {
    u16::try_from(ch.len_utf8()).unwrap_or(4)
}

/// Cells a character covers two of: CJK, Hangul, full-width forms and
/// emoji, as the grid's composition counts them.
fn wide(c: char) -> bool {
    matches!(u32::from(c), 0x1100..=0x115F | 0x2E80..=0xA4CF | 0xAC00..=0xD7A3 | 0xF900..=0xFAFF | 0xFE30..=0xFE4F | 0xFF00..=0xFF60 | 0xFFE0..=0xFFE6 | 0x1F300..=0x1FAFF | 0x20000..=0x3FFFD)
}

/// A mark that joins the character before it rather than taking a cell.
fn joins(c: char) -> bool {
    matches!(u32::from(c), 0x0300..=0x036F | 0x200B..=0x200F | 0x20D0..=0x20FF | 0xFE00..=0xFE0F)
}

fn style(buffer: &mut GridBuffer, at: usize, style: &Style, colors: &FrameColors) {
    let cell = &mut buffer.cells[at];
    for (on, flag) in [
        (style.bold, CELL_BOLD),
        (style.italic, CELL_ITALIC),
        (style.faint, CELL_FAINT),
        (style.blink, CELL_BLINK),
        (style.inverse, CELL_INVERSE),
        (style.invisible, CELL_INVISIBLE),
        (style.strikethrough, CELL_STRIKETHROUGH),
        (style.overline, CELL_OVERLINE),
    ] {
        if on {
            cell.flags |= flag;
        }
    }
    cell.underline = u8::from(style.underline);
    let meta = &mut buffer.metadata[at];
    let (kind, index, fg) = resolve(style.fg, colors);
    (meta.foreground_kind, meta.foreground_palette_index) = (kind, index);
    [cell.foreground_r, cell.foreground_g, cell.foreground_b] = fg;
    let (kind, index, bg) = resolve(style.bg, colors);
    (meta.background_kind, meta.background_palette_index) = (kind, index);
    [cell.background_r, cell.background_g, cell.background_b] = bg;
}

/// A colour's provenance and its RGB against `colors`' palette.
fn resolve(color: Color, colors: &FrameColors) -> (u8, u8, [u8; 3]) {
    match color {
        Color::Default => (COLOR_KIND_DEFAULT, 0, [0; 3]),
        Color::Palette { index } => {
            let Rgb { r, g, b } = colors.palette[usize::from(index)];
            (COLOR_KIND_PALETTE, index, [r, g, b])
        }
        Color::Rgb { r, g, b } => (COLOR_KIND_RGB, 0, [r, g, b]),
    }
}

/// The colours a read screen resolves by: the live terminal's palette
/// when one is on screen, else the theme's with xterm's cube and ramp,
/// over the theme's own default ink and ground.
pub(crate) fn colors(
    live: Option<&GridFrame>,
    theme: &phux_client_runtime::engine::TerminalTheme,
) -> FrameColors {
    let rgb = |[r, g, b]: [u8; 3]| Rgb { r, g, b };
    let palette = live.map_or_else(
        || {
            let mut palette = Box::new([Rgb::default(); 256]);
            for (index, entry) in palette.iter_mut().enumerate() {
                *entry = theme
                    .ansi16
                    .get(index)
                    .map_or_else(|| xterm(index), |c| rgb(*c));
            }
            palette
        },
        |frame| frame.colors.palette.clone(),
    );
    FrameColors {
        background: rgb(theme.background),
        foreground: rgb(theme.foreground),
        palette,
        ..FrameColors::default()
    }
}

/// xterm's 256-colour cube (16..=231) and grey ramp (232..=255).
fn xterm(index: usize) -> Rgb {
    let index = u8::try_from(index).unwrap_or(u8::MAX);
    let level = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
    if index >= 232 {
        let v = 8 + (index - 232) * 10;
        return Rgb { r: v, g: v, b: v };
    }
    let n = index.saturating_sub(16);
    Rgb {
        r: level(n / 36),
        g: level((n / 6) % 6),
        b: level(n % 6),
    }
}
