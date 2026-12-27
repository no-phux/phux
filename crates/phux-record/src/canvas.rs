//! Several terminals on one screen, and the bytes that draw it.
//!
//! A frame is put together from nothing each time: [`Canvas::clear`], then
//! every pane, line and note, then [`Canvas::update`]. Only what differs from
//! the frame before is written.

use std::io::Write as _;

use phux_core::screen::{CellColor, CellStyle, CursorState, RenderedCell, RenderedFrame};

/// A place or a size in cells, across and down.
pub type Cells = (u16, u16);

/// A recording as it is drawn.
#[derive(Debug)]
pub struct Canvas {
    frame: RenderedFrame,
    /// What the bytes so far have drawn.
    drawn: Option<RenderedFrame>,
}

impl Canvas {
    /// An empty one.
    #[must_use]
    pub fn new((cols, rows): Cells) -> Self {
        Self {
            frame: RenderedFrame::blank(cols, rows),
            drawn: None,
        }
    }

    /// Begin the next frame.
    pub fn clear(&mut self) {
        self.frame = RenderedFrame::blank(self.frame.cols, self.frame.rows);
    }

    /// Put a terminal's upper left corner `at` a place. What does not fit in
    /// `size` is left out.
    pub fn pane(&mut self, pane: &RenderedFrame, at: Cells, size: Cells) {
        let cols = size.0.min(pane.cols);
        for row in 0..size.1.min(pane.rows) {
            for col in 0..cols {
                let Some(cell) = pane.cell(row, col) else {
                    continue;
                };
                // Half of a wide letter is no letter.
                let is_cut = col + 1 == cols
                    && pane
                        .cell(row, col + 1)
                        .is_some_and(|next| next.grapheme.is_empty());
                let grapheme = if is_cut { " " } else { &cell.grapheme };
                self.set((at.0 + col, at.1 + row), grapheme, cell.style);
            }
        }
    }

    /// Put plain text at a place, a cell for each character.
    pub fn text(&mut self, text: &str, at: Cells, style: CellStyle) {
        let mut letter = [0; 4];
        for (col, c) in (at.0..).zip(text.chars()) {
            self.set((col, at.1), c.encode_utf8(&mut letter), style);
        }
    }

    /// Show the cursor there, or nowhere.
    pub fn cursor(&mut self, at: Option<Cells>) {
        self.frame.cursor = at.map(|(x, y)| CursorState {
            x,
            y,
            visible: true,
        });
    }

    /// The frame as it is now.
    #[must_use]
    pub const fn frame(&self) -> &RenderedFrame {
        &self.frame
    }

    /// The bytes that turn what a terminal of this size shows into this frame,
    /// none if it shows that. The first of them take nothing for granted.
    pub fn update(&mut self) -> Vec<u8> {
        if self.drawn.as_ref() == Some(&self.frame) {
            return Vec::new();
        }
        let mut out = b"\x1b[?2026h\x1b[?25l".to_vec();
        if self.drawn.is_none() {
            out.extend(b"\x1b[0m\x1b[2J");
        }
        let mut pen = Pen::default();
        for (at, cell) in self.frame.cells.iter().enumerate() {
            let had = self.drawn.as_ref().map(|drawn| &drawn.cells[at]);
            // The left half of a wide letter draws both.
            if had != Some(cell) && !cell.grapheme.is_empty() {
                pen.draw(&mut out, at, self.frame.cols, cell);
            }
        }
        out.extend(b"\x1b[0m");
        if let Some(cursor) = &self.frame.cursor {
            go(&mut out, (cursor.x, cursor.y));
            out.extend(b"\x1b[?25h");
        }
        out.extend(b"\x1b[?2026l");
        self.drawn = Some(self.frame.clone());
        out
    }

    fn set(&mut self, at: Cells, grapheme: &str, style: CellStyle) {
        if let Some(cell) = self.frame.cell_mut(at.1, at.0) {
            grapheme.clone_into(&mut cell.grapheme);
            cell.style = style;
        }
    }
}

/// Where the bytes so far have left a terminal.
#[derive(Default)]
struct Pen {
    /// The cell after the last one drawn, if the cursor is surely there.
    next: Option<usize>,
    style: Option<CellStyle>,
}

impl Pen {
    fn draw(&mut self, out: &mut Vec<u8>, at: usize, cols: u16, cell: &RenderedCell) {
        let cols = usize::from(cols);
        if self.next != Some(at) {
            let cells = |n: usize| u16::try_from(n).unwrap_or(u16::MAX);
            go(out, (cells(at % cols), cells(at / cols)));
        }
        if self.style != Some(cell.style) {
            put_on(out, cell.style);
            self.style = Some(cell.style);
        }
        out.extend(cell.grapheme.as_bytes());
        // A terminal may take a letter that is no plain one for wider or
        // narrower, and at the end of a line the cursor stays.
        let is_sure = cell.grapheme.is_ascii() && !(at + 1).is_multiple_of(cols);
        self.next = is_sure.then_some(at + 1);
    }
}

fn go(out: &mut Vec<u8>, (x, y): Cells) {
    // Writing to memory does not fail.
    let _ = write!(out, "\x1b[{};{}H", u32::from(y) + 1, u32::from(x) + 1);
}

/// Make the pen exactly this, whatever it was.
fn put_on(out: &mut Vec<u8>, style: CellStyle) {
    out.extend(b"\x1b[0");
    let marks = [
        (style.bold, ";1"),
        (style.faint, ";2"),
        (style.italic, ";3"),
        (style.underline, ";4"),
        (style.blink, ";5"),
        (style.inverse, ";7"),
        (style.invisible, ";8"),
        (style.strikethrough, ";9"),
        (style.overline, ";53"),
    ];
    for (_, mark) in marks.into_iter().filter(|(is_on, _)| *is_on) {
        out.extend(mark.as_bytes());
    }
    for (color, of) in [(style.fg, 38), (style.bg, 48)] {
        let _ = match color {
            CellColor::Default => Ok(()),
            CellColor::Palette { index } => write!(out, ";{of};5;{index}"),
            CellColor::Rgb { r, g, b } => write!(out, ";{of};2;{r};{g};{b}"),
        };
    }
    out.push(b'm');
}

#[cfg(test)]
mod tests {
    use phux_core::screen::{CellColor, CellStyle, RenderedFrame};

    use super::Canvas;
    use crate::{RecordError, Replayer};

    fn shown(cols: u16, rows: u16, bytes: &str) -> Result<RenderedFrame, RecordError> {
        let mut screen = Replayer::new(cols, rows)?;
        screen.feed(bytes.as_bytes());
        let sampled = screen.sample()?;
        Ok(sampled.map_or_else(|| RenderedFrame::blank(0, 0), |it| it.frame))
    }

    /// The bytes of each frame, played after those before it, show that frame.
    #[test]
    fn what_is_played_is_what_was_drawn() -> Result<(), RecordError> {
        let mut canvas = Canvas::new((12, 3));
        let mut screen = Replayer::new(12, 3)?;
        // Another program was here.
        screen.feed(b"\x1b[41mleft over");
        let frames = [
            "\x1b[1;38;5;42mred\x1b[0m \x1b[48;2;1;2;3mrgb\r\nツ\u{301}x",
            "red rgb\r\nツx\x1b[4;9mend",
            "\x1b[?25l",
            "a\u{1f469}\u{200d}\u{1f4bb}b",
        ];
        for bytes in frames {
            let pane = shown(8, 2, bytes)?;
            canvas.clear();
            canvas.text("|||", (8, 0), CellStyle::default());
            canvas.pane(&pane, (0, 1), (8, 2));
            let cursor = pane.cursor.as_ref().filter(|cursor| cursor.visible);
            canvas.cursor(cursor.map(|cursor| (cursor.x, cursor.y + 1)));
            screen.feed(&canvas.update());
            let played = screen.sample()?.map(|sampled| sampled.frame);
            let played = played.ok_or_else(|| RecordError::Replay("no frame".to_owned()))?;
            assert_eq!(played.cells, canvas.frame().cells, "{bytes:?}");
            let visible = played.cursor.filter(|cursor| cursor.visible);
            assert_eq!(visible, canvas.frame().cursor, "{bytes:?}");
        }
        Ok(())
    }

    #[test]
    fn what_does_not_fit_is_left_out() -> Result<(), RecordError> {
        let mut canvas = Canvas::new((4, 2));
        canvas.pane(&shown(6, 3, "aツツ\r\nb\r\nc")?, (0, 0), (4, 2));
        canvas.text("xyz", (3, 1), CellStyle::default());
        let line = |row: u16| -> String {
            let cells = (0..4).filter_map(|col| canvas.frame().cell(row, col));
            cells.map(|cell| cell.grapheme.as_str()).collect()
        };
        assert_eq!((line(0), line(1)), ("aツ ".to_owned(), "b  x".to_owned()));
        Ok(())
    }

    #[test]
    fn a_frame_that_changes_little_takes_few_bytes() {
        let mut canvas = Canvas::new((80, 24));
        assert!(canvas.update().len() > 80 * 24);
        canvas.clear();
        let style = CellStyle {
            fg: CellColor::Palette { index: 1 },
            ..CellStyle::default()
        };
        canvas.text("on", (5, 2), style);
        let update = canvas.update();
        assert_eq!(
            String::from_utf8_lossy(&update),
            "\x1b[?2026h\x1b[?25l\x1b[3;6H\x1b[0;38;5;1mon\x1b[0m\x1b[?2026l"
        );
        assert!(canvas.update().is_empty());
    }
}
