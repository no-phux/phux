//! Synthesize `TERMINAL_SNAPSHOT` replay bytes from a `libghostty_vt::Terminal`.
//!
//! The replay is a self-contained VT sequence that
//! reproduces the grid on a fresh terminal of the same size. Order: reset, rows with SGR
//! deltas and OSC 8 links (soft wraps preserved), then cursor and mode bits.

use std::cell::Cell;

use phux_core::screen::{
    CellColor, CellInfo, CellStyle, CursorState, RENDERED_FORMAT_HTML, RENDERED_FORMAT_VT,
    ROW_WINDOW_MAX, RenderedScreen, SCHEMA_VERSION, ScreenState, SemanticContent, SoftWrap,
    TRUNCATED_ROW_WINDOW,
};
use phux_vt::{
    kitty_replay,
    render_pool::{RenderPool, RenderWalk, TerminalGeneration},
};

use libghostty_vt::{
    RenderState, Terminal as GhosttyTerminal,
    fmt::{Extras, Format},
    grid_ref::GridRef,
    mode::Mode,
    point::{Coordinate as PointCoordinate, Point},
    render::{CellIteration, CellIterator, RowIteration, RowIterator, Snapshot},
    screen::{CellSemanticContent, CellWide, RowSemanticPrompt, Screen},
    selection::Selection,
    terminal::CursorStyle as CursorVisualStyle,
};

mod encoding;
mod marks;
mod projection;
mod rendered;
mod snapshot;
mod text_block;

pub use text_block::{RowCount, text_block};

use encoding::{emit_cluster_mode, emit_epilogue, emit_own_colors, emit_palette, emit_screen_mode};
use projection::history_window_start;
use snapshot::{paint_rows, replay_kitty_graphics_bounded, write_full_paint_prologue};

/// `Some(0)` scrollback request sentinel: "all retained history".
pub const SCROLLBACK_ALL: u32 = 0;

/// Per-read byte budget for a `GET_SCREEN` rendered capture. Measured before
/// allocating; exceeding it refuses the request rather than truncating.
const RENDER_BUDGET_BYTES: usize = 8 * 1024 * 1024;

/// One history read: rows, their soft-wrap bits, and whether older retained
/// rows fell outside the window.
#[derive(Debug, Default)]
struct ScrollbackWindow {
    /// History rows in the window, oldest first, right-trimmed.
    lines: Vec<String>,
    /// Indices into [`Self::lines`] whose row continues onto the next.
    wrapped: Vec<u32>,
    /// True when retained history existed above the returned window.
    truncated: bool,
}

/// Errors that can occur while synthesising a snapshot.
#[derive(Debug, thiserror::Error)]
pub enum SynthesisError {
    /// Surfaced from libghostty-vt.
    #[error("libghostty: {0}")]
    Ghostty(#[from] libghostty_vt::Error),
    /// A `write!` into the snapshot buffer failed.
    #[error("snapshot buffer write failed")]
    Buffer,
    /// Kitty graphics replay failed while projecting libghostty image state.
    #[error("kitty replay: {0}")]
    KittyReplay(#[from] kitty_replay::KittyReplayError),
    /// Caller-owned aggregate bootstrap byte budget was exhausted.
    #[error("snapshot byte limit exceeded")]
    LimitExceeded,
    /// Host allocation failed while reserving bounded synthesis storage.
    #[error("snapshot allocation failed")]
    OutOfMemory,
    /// The engine could not make or size a terminal.
    #[error("there is no terminal")]
    TerminalUnavailable,
    /// A since-agent `GET_SCREEN` found no record of where the agent
    /// started.
    #[error("no record of where the pane's agent started")]
    NoAgentStart,
    /// A rendered `GET_SCREEN` capture would exceed the per-read budget.
    /// Callers must surface this as `RESOURCE_EXHAUSTED`, not an empty reply.
    #[error("rendered capture would be {required} bytes, over the {budget}-byte budget")]
    RenderBudgetExceeded {
        /// The Formatter's own measured byte count for the requested
        /// selection/format.
        required: usize,
        /// The server's per-read budget the request exceeded.
        budget: usize,
    },
}

struct BoundedSnapshotBytes {
    bytes: Vec<u8>,
    max_bytes: usize,
}

impl BoundedSnapshotBytes {
    const fn new(max_bytes: usize) -> Self {
        Self {
            bytes: Vec::new(),
            max_bytes,
        }
    }

    const fn check(&self) -> Result<(), SynthesisError> {
        if self.bytes.len() <= self.max_bytes {
            Ok(())
        } else {
            Err(SynthesisError::LimitExceeded)
        }
    }

    /// Append what `write` puts in a buffer of about `guess` bytes. When that
    /// is too small, it names the size it needs and runs once more.
    fn append_with(
        &mut self,
        guess: usize,
        mut write: impl FnMut(&mut [u8]) -> Result<usize, libghostty_vt::Error>,
    ) -> Result<(), SynthesisError> {
        let start = self.bytes.len();
        let mut room = guess.min(self.max_bytes.saturating_sub(start));
        loop {
            self.bytes.truncate(start);
            self.bytes
                .try_reserve_exact(room)
                .map_err(|_| SynthesisError::OutOfMemory)?;
            self.bytes.resize(start + room, 0);
            match write(&mut self.bytes[start..]) {
                Ok(written) => {
                    self.bytes.truncate(start + written);
                    return Ok(());
                }
                Err(libghostty_vt::Error::OutOfSpace { required }) if required > room => {
                    room = required;
                }
                Err(error) => return Err(error.into()),
            }
            if start + room > self.max_bytes {
                return Err(SynthesisError::LimitExceeded);
            }
        }
    }

    fn into_inner(self) -> Vec<u8> {
        self.bytes
    }
}

impl std::io::Write for BoundedSnapshotBytes {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let remaining = self.max_bytes.saturating_sub(self.bytes.len());
        if buf.len() > remaining {
            return Err(std::io::Error::other("snapshot byte limit exceeded"));
        }
        self.bytes.try_reserve(buf.len()).map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::OutOfMemory,
                "snapshot allocation failed",
            )
        })?;
        self.bytes.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Pooled per-pane snapshot scaffolding over a [`RenderPool`].
///
/// The free [`synthesize`] function is the one-shot wrapper.
///
/// Any walk of the same terminal through another render state drains the
/// terminal's dirty bits and would leave the pooled rows stale, so every such
/// walk here marks the pool for a rebuild (`note_foreign_walk`).
#[derive(Debug)]
pub struct SnapshotSynthesizer<'alloc> {
    /// Pooled render state + row/cell iterators, rebuilt by
    /// [`RenderPool::begin`] on a geometry change or a
    /// [`Self::pool_generation`] bump.
    pool: RenderPool<'alloc>,
    /// Generation handed to [`RenderPool::begin`]; bumped to force a rebuild
    /// after a foreign render state consumed the terminal's dirty bits.
    pool_generation: TerminalGeneration,
    /// Set by any walk of a terminal through a render state other than
    /// [`Self::pool`]; the next walk of the pool rebuilds it.
    foreign_walk: Cell<bool>,
}

impl<'alloc> SnapshotSynthesizer<'alloc> {
    /// Allocate a fresh pool of render iterators. Do this once per pane.
    pub fn new() -> Result<Self, SynthesisError> {
        Ok(Self {
            pool: RenderPool::new()?,
            pool_generation: 0,
            foreign_walk: Cell::new(false),
        })
    }

    /// Emit a VT sequence that reproduces `terminal`'s viewport on a fresh
    /// terminal, plus the queried `(cols, rows)`.
    ///
    /// A full snapshot builds a fresh render state each call, so
    /// it marks the pool for a rebuild.
    pub fn synthesize(
        &self,
        terminal: &GhosttyTerminal<'alloc>,
    ) -> Result<SnapshotBytes, SynthesisError> {
        self.note_foreign_walk();
        Self::synthesize_bounded(
            terminal,
            usize::MAX,
            phux_protocol::caps::ImageProtocolSet::all(),
        )
    }

    /// Synthesize supported image protocols without exceeding `max_bytes`.
    pub(crate) fn synthesize_bounded(
        terminal: &GhosttyTerminal<'alloc>,
        max_bytes: usize,
        image_protocols: phux_protocol::caps::ImageProtocolSet,
    ) -> Result<SnapshotBytes, SynthesisError> {
        let (cols, rows) = (terminal.cols()?, terminal.rows()?);
        let mut out = BoundedSnapshotBytes::new(max_bytes);
        write_full_paint_prologue(&mut out, terminal)?;
        let (_, part) = paint_rows(terminal, Point::Viewport, (0, usize::from(rows)), &mut out)?;
        replay_kitty_graphics_bounded(terminal, &mut out, image_protocols)?;
        emit_epilogue(
            &mut out.bytes,
            &RenderState::new()?.update(terminal)?,
            terminal,
        )?;
        out.bytes
            .extend_from_slice(part.at_cursor(terminal)?.as_bytes());
        out.check()?;

        Ok(SnapshotBytes {
            cols,
            rows,
            bytes: out.into_inner(),
            scrollback: Vec::new(),
            leaves_out: false,
        })
    }

    /// Like [`Self::synthesize`], but also primes the client's scrollback with
    /// up to `scrollback` history rows (`None` viewport only, [`SCROLLBACK_ALL`]
    /// everything, `Some(n)` the most recent `n`).
    ///
    /// History goes into [`SnapshotBytes::scrollback`], followed by an `SU`
    /// that scrolls it off the top so the viewport replay's `ED 2` cannot
    /// erase it. The client applies `scrollback` then `bytes`.
    pub fn synthesize_with_scrollback(
        &self,
        terminal: &GhosttyTerminal<'alloc>,
        scrollback: Option<u32>,
    ) -> Result<SnapshotBytes, SynthesisError> {
        self.synthesize_with_scrollback_bounded(
            terminal,
            scrollback,
            usize::MAX,
            phux_protocol::caps::ImageProtocolSet::all(),
        )
    }

    /// Synthesize viewport and scrollback within one aggregate byte ceiling,
    /// omitting unsupported image protocols before allocating replay payloads.
    pub(crate) fn synthesize_with_scrollback_bounded(
        &self,
        terminal: &GhosttyTerminal<'alloc>,
        scrollback: Option<u32>,
        max_bytes: usize,
        image_protocols: phux_protocol::caps::ImageProtocolSet,
    ) -> Result<SnapshotBytes, SynthesisError> {
        self.note_foreign_walk();
        let mut snap = Self::synthesize_bounded(terminal, max_bytes, image_protocols)?;
        let total = terminal.scrollback_rows()?;
        let Some(want) = scrollback else {
            snap.leaves_out = total > 0;
            return Ok(snap);
        };
        snap.leaves_out = history_window_start(total, want) > 0;
        let remaining = max_bytes
            .checked_sub(snap.bytes.capacity())
            .ok_or(SynthesisError::LimitExceeded)?;
        snap.scrollback =
            Self::scrollback_styled_bytes_bounded(terminal, want, snap.rows, remaining)?;
        Ok(snap)
    }
}

/// One-shot synthesis; a pane keeps a [`SnapshotSynthesizer`].
pub fn synthesize(terminal: &GhosttyTerminal<'_>) -> Result<SnapshotBytes, SynthesisError> {
    SnapshotSynthesizer::new()?.synthesize(terminal)
}

pub use phux_terminal_api::grid::SnapshotBytes;

impl From<SynthesisError> for phux_terminal_api::grid::CaptureError {
    fn from(error: SynthesisError) -> Self {
        match error {
            SynthesisError::LimitExceeded => Self::LimitExceeded,
            SynthesisError::OutOfMemory => Self::OutOfMemory,
            SynthesisError::TerminalUnavailable => Self::TerminalUnavailable,
            SynthesisError::RenderBudgetExceeded { required, budget } => {
                Self::RenderBudgetExceeded { required, budget }
            }
            other => Self::Engine(other.to_string()),
        }
    }
}

/// The viewport half of a [`ScreenState`] projection.
struct ViewportProjection {
    /// Grid width in cells at the moment of the walk.
    cols: u16,
    /// Grid height in cells at the moment of the walk.
    rows: u16,
    /// Viewport-resident cursor, or `None` when it is scrolled out.
    cursor: Option<CursorState>,
    /// Plain-text rows, right-trimmed, top first.
    lines: Vec<String>,
    /// Indices into [`Self::lines`] whose row continues onto the next.
    wrapped: Vec<u32>,
    /// Sparse per-cell projection, `None` when the caller did not ask.
    cells: Option<Vec<CellInfo>>,
}

/// The snapshot's `(cols, rows)` as one read.
fn grid_dims(snapshot: &Snapshot<'_, '_>) -> Result<(u16, u16), SynthesisError> {
    Ok((snapshot.cols()?, snapshot.rows()?))
}

/// Walk viewport rows top-down, stopping at the snapshot's reported height
/// (the size it is shown at).
fn walk_viewport_rows<'alloc, F>(
    rows: &mut RowIterator<'alloc>,
    snapshot: &Snapshot<'alloc, '_>,
    rows_n: u16,
    mut visit: F,
) -> Result<(), SynthesisError>
where
    F: FnMut(u16, &RowIteration<'alloc, '_>) -> Result<(), SynthesisError>,
{
    let mut row_iter = rows.update(snapshot)?;
    let mut row_index: u16 = 0;
    while let Some(row) = row_iter.next() {
        if row_index >= rows_n {
            break;
        }
        visit(row_index, row)?;
        row_index += 1;
    }
    Ok(())
}

/// Soft-wrap bit of one viewport row: true when it continues onto the next.
fn viewport_row_is_wrapped(row: &RowIteration<'_, '_>) -> Result<bool, SynthesisError> {
    Ok(row.raw_row()?.is_wrapped()?)
}

/// Mouse DEC modes the epilogue replays.
pub(crate) const MOUSE_MODES: [(Mode, &[u8]); 9] = [
    // Tracking level: which events the program asked to receive.
    (Mode::X10_MOUSE, b"9"),
    (Mode::NORMAL_MOUSE, b"1000"),
    (Mode::BUTTON_MOUSE, b"1002"),
    (Mode::ANY_MOUSE, b"1003"),
    // Report encoding: how those events are framed on the way back in.
    (Mode::UTF8_MOUSE, b"1005"),
    (Mode::SGR_MOUSE, b"1006"),
    (Mode::URXVT_MOUSE, b"1015"),
    (Mode::SGR_PIXELS_MOUSE, b"1016"),
    // libghostty defaults 1007 on; an app that opted out must stay out.
    (Mode::ALT_SCROLL, b"1007"),
];

#[cfg(test)]
mod tests;

#[cfg(test)]
mod random_vt;
