//! One frame: the blocks, the lines between them, and the cursor.

use std::collections::BTreeMap;
use std::io::{self, Write};

use phux_client_core::blocks::{Area, Tiles};
use phux_core::block::{Axis, BlockKey};

use super::pane::Pane;
use crate::attach::paint::end_of_frame_cursor;
use crate::attach::render::{ReplicaWalk, SyncOutput, write_cup};

/// A tile's place in the host's terms.
pub(super) fn place(area: Area) -> ((u16, u16), (u16, u16)) {
    let cell = |n: u32| u16::try_from(n).unwrap_or(u16::MAX);
    (
        (cell(area.x), cell(area.y)),
        (cell(area.width), cell(area.height)),
    )
}

/// Write a frame. With `whole` nothing on the host's screen is trusted.
pub(super) fn frame(
    out: &mut Vec<u8>,
    tiles: &Tiles,
    panes: &mut BTreeMap<BlockKey, Pane>,
    focus: BlockKey,
    whole: bool,
) -> io::Result<()> {
    let sync = SyncOutput::begin(out)?;
    if whole {
        out.write_all(b"\x1b[0m\x1b[?25l\x1b[2J")?;
        for divider in &tiles.dividers {
            line(out, divider.area, divider.axis)?;
        }
    }
    let mut cursor = None;
    let mut origin = None;
    for tile in &tiles.spots {
        let (at, size) = place(tile.area);
        let block = tile.spot.drawn;
        if block == focus {
            origin = Some(at);
        }
        let Some(pane) = panes.get_mut(&block) else {
            continue;
        };
        let extent = pane.extent();
        let (Some(picture), Some(extent)) = (&pane.shown, extent) else {
            if let Some(note) = &pane.note {
                say(out, note, at, size)?;
            }
            continue;
        };
        let walk = ReplicaWalk {
            terminal: &picture.terminal,
            generation: picture.number,
        };
        let drawn = pane
            .renderer
            .render_at_letterboxed(walk, out, at, size, extent, whole);
        drawn.map_err(io::Error::other)?;
        if block == focus {
            cursor = pane.renderer.last_cursor();
        }
    }
    end_of_frame_cursor(out, cursor, origin)?;
    sync.end(out)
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

/// A server's words in a pane that has nothing else, on one line.
fn say(out: &mut Vec<u8>, note: &str, (x, y): (u16, u16), size: (u16, u16)) -> io::Result<()> {
    if size.1 == 0 {
        return Ok(());
    }
    // Anything but plain letters could move the cursor or take two cells.
    let plain = note.chars().filter(|c| (' '..='~').contains(c));
    let text: String = plain.take(size.0.into()).collect();
    write_cup(out, y, x)?;
    out.write_all(b"\x1b[0m")?;
    out.write_all(text.as_bytes())
}
