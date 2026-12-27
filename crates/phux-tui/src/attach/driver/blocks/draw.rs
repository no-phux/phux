//! One frame: the blocks, the lines between them, what is said on top, and
//! the cursor.

use std::collections::BTreeMap;
use std::io::{self, Write};

use phux_client_core::blocks::{Area, Tiles};
use phux_core::block::{Axis, BlockKey};
use ratatui::layout::Rect;

use super::bar::Bar;
use super::copy::marks;
use super::pane::Pane;
use crate::attach::driver::overlay_paint::paint_copy_mode_status;
use crate::attach::paint::end_of_frame_cursor;
use crate::attach::render::{ReplicaWalk, SyncOutput, write_cup};
use crate::render::Theme;
use crate::render::overlay::{CopyMarks, OverlayState};

/// Most lines a note takes.
const NOTE_LINES: usize = 3;

type Cells = (u16, u16);

/// A tile's place in the host's terms.
pub(super) fn place(area: Area) -> (Cells, Cells) {
    let cell = |n: u32| u16::try_from(n).unwrap_or(u16::MAX);
    (
        (cell(area.x), cell(area.y)),
        (cell(area.width), cell(area.height)),
    )
}

/// What a frame is made of.
pub(super) struct Frame<'a> {
    pub(super) tiles: &'a Tiles,
    pub(super) panes: &'a mut BTreeMap<BlockKey, Pane>,
    pub(super) focus: BlockKey,
    /// The part of the host's screen that blocks are in.
    pub(super) host: Area,
    /// The bar, the size of all of that screen, and the session's name.
    pub(super) bar: Option<(&'a mut Bar, Cells, &'a str)>,
    /// Nothing on the host's screen is to be trusted.
    pub(super) whole: bool,
    /// Something about all of it, on its last lines.
    pub(super) news: Option<&'a str>,
    /// What the person is asked, over everything.
    pub(super) dialog: &'a OverlayState,
    /// The pane that is copied from. What is asked is its selection then.
    pub(super) copies: Option<BlockKey>,
    /// A search there waits for older lines.
    pub(super) looks: bool,
    pub(super) theme: &'a Theme,
}

impl Frame<'_> {
    pub(super) fn write(self, out: &mut Vec<u8>) -> io::Result<()> {
        let sync = SyncOutput::begin(out)?;
        if self.whole {
            out.write_all(b"\x1b[0m\x1b[?25l\x1b[2J")?;
            for divider in &self.tiles.dividers {
                line(out, divider.area, divider.axis)?;
            }
        }
        let mut cursor = None;
        let mut origin = None;
        let selection = self.copies.and_then(|_| self.dialog.copy_selection());
        for tile in &self.tiles.spots {
            let (at, size) = place(tile.area);
            let block = tile.spot.drawn;
            let Some(pane) = self.panes.get_mut(&block) else {
                continue;
            };
            let marks = if self.copies == Some(block) {
                marks(self.dialog, pane)
            } else {
                CopyMarks::default()
            };
            pane.renderer.set_copy_marks(marks);
            let shown = pane_in(out, pane, at, size, self.whole)?;
            if block == self.focus {
                origin = Some(at);
                cursor = shown;
            }
        }
        if let Some(selection) = selection {
            let ((x, y), (w, h)) = place(self.host);
            let content = crate::layout::Rect { x, y, w, h };
            let dims = (x.saturating_add(w), y.saturating_add(h));
            let search = self.dialog.copy_search_status();
            let waits = self.looks.then_some("looking in older lines");
            let search = waits.or(search.as_deref());
            paint_copy_mode_status(out, selection, search, content, dims, self.theme)?;
            cursor = None;
        }
        if let Some(news) = self.news {
            let (at, size) = place(self.host);
            note(out, news, at, size)?;
            cursor = None;
        }
        if let Some((bar, size, session)) = self.bar {
            bar.write(out, size, session, self.whole)?;
        }
        if self.copies.is_none() && self.dialog.is_active() {
            let ((x, y), (width, height)) = place(self.host);
            let content = Rect::new(x, y, width, height);
            let clip = self.dialog.active_bounds(content).unwrap_or(content);
            let dims = (x.saturating_add(width), y.saturating_add(height));
            self.dialog
                .paint_clipped(out, dims, content, clip, self.theme.shadow)?;
            cursor = None;
        }
        end_of_frame_cursor(out, cursor, origin)?;
        sync.end(out)
    }
}

/// Draw a pane, and say where its cursor is, if that is to be seen.
fn pane_in(
    out: &mut Vec<u8>,
    pane: &mut Pane,
    at: Cells,
    size: Cells,
    whole: bool,
) -> io::Result<Option<Cells>> {
    // What was on top of it is not what its renderer thinks is there.
    let whole = whole || pane.covered;
    let mut cursor = None;
    let mut below = 0;
    let mut is_cut_off = false;
    let renderer = &mut pane.renderer;
    if let Some(picture) = pane.shown.seen() {
        let walk = ReplicaWalk {
            terminal: picture.terminal(),
            generation: picture.number(),
        };
        if whole {
            renderer.invalidate_front();
        }
        renderer
            .render_at_letterboxed(walk, out, at, size, picture.extent(), whole)
            .map_err(io::Error::other)?;
        below = picture.below();
        is_cut_off = picture.leaves_out() && picture.is_at_top();
        cursor = renderer.last_cursor().filter(|_| below == 0);
    }
    if below > 0 {
        let more = if is_cut_off {
            ", older ones are not here"
        } else {
            ""
        };
        let mark = format!(" {below} lines down{more} ");
        let width = u16::try_from(mark.len()).unwrap_or(u16::MAX);
        if width <= size.0 && size.1 > 0 {
            mark_at(out, &mark, (at.0 + size.0 - width, at.1))?;
        }
    }
    if let Some(text) = &pane.note {
        note(out, text, at, size)?;
        cursor = None;
    }
    pane.covered = below > 0 || pane.note.is_some();
    Ok(cursor)
}

fn line(out: &mut Vec<u8>, area: Area, axis: Axis) -> io::Result<()> {
    let ((x, y), (width, height)) = place(area);
    let mark = match axis {
        Axis::Row => "│",
        Axis::Column => "─",
    };
    for row in 0..height {
        write_cup(out, y.saturating_add(row), x)?;
        out.write_all(mark.repeat(width.into()).as_bytes())?;
    }
    Ok(())
}

/// A few words on the last lines of an area.
fn note(out: &mut Vec<u8>, text: &str, (x, y): Cells, (width, height): Cells) -> io::Result<()> {
    let lines = wrap(text, width.into());
    let shown = lines.len().min(height.into());
    let last = y.saturating_add(height);
    let rows = last.saturating_sub(u16::try_from(shown).unwrap_or(0))..last;
    for (row, line) in rows.zip(&lines) {
        mark_at(
            out,
            &format!("{line:<width$}", width = width.into()),
            (x, row),
        )?;
    }
    Ok(())
}

fn mark_at(out: &mut Vec<u8>, text: &str, (x, y): Cells) -> io::Result<()> {
    write_cup(out, y, x)?;
    out.write_all(b"\x1b[0;7m")?;
    out.write_all(text.as_bytes())?;
    out.write_all(b"\x1b[0m")
}

/// Words on lines of so many cells. Some come from a server, and anything but
/// plain letters could move the cursor or take two cells.
fn wrap(text: &str, width: usize) -> Vec<String> {
    let plain: String = text.chars().filter(|c| (' '..='~').contains(c)).collect();
    let mut lines: Vec<String> = Vec::new();
    for word in plain.split_whitespace() {
        let word = &word[..word.len().min(width)];
        match lines.last_mut() {
            Some(line) if line.len() + 1 + word.len() <= width => {
                line.push(' ');
                line.push_str(word);
            }
            _ => lines.push(word.to_owned()),
        }
    }
    lines.truncate(NOTE_LINES);
    lines
}

#[cfg(test)]
mod tests {
    use super::{note, wrap};

    #[test]
    fn a_note_fits_where_it_is_put() -> std::io::Result<()> {
        assert_eq!(wrap("one two three", 8), ["one two", "three"]);
        assert_eq!(wrap("one\x1b[2J\n two", 80), ["one[2J two"]);
        assert_eq!(wrap("unbelievable", 4), ["unbe"]);
        assert_eq!(wrap("a b c d e", 1).len(), 3);
        assert!(wrap("a b", 0).iter().all(String::is_empty));
        let mut out = Vec::new();
        note(&mut out, "one two", (5, 2), (4, 3))?;
        let said = String::from_utf8_lossy(&out).into_owned();
        assert_eq!(
            said,
            "\x1b[4;6H\x1b[0;7mone \x1b[0m\x1b[5;6H\x1b[0;7mtwo \x1b[0m"
        );
        out.clear();
        note(&mut out, "one two", (0, 0), (4, 0))?;
        assert!(out.is_empty());
        Ok(())
    }
}
