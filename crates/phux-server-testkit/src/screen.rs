//! `Screen`: feed server-emitted VT bytes into a fresh libghostty `Terminal`
//! and read the grid back as right-trimmed plain-text rows, walked through
//! the same `RenderPool` the production client uses. Walk failures degrade
//! to empty rows rather than panicking inside an assertion helper.

use std::collections::HashMap;

use libghostty_vt::Terminal as GhosttyTerminal;
use libghostty_vt::screen::CellWide;
use libghostty_vt::{
    point::{Coordinate as PointCoordinate, Point},
    terminal::ScrollViewport,
};
use phux_protocol::ids::{BootstrapId, ResourceId, StreamId};
use phux_protocol::wire::frame::FrameKind;
use phux_vt::render_pool::{RenderPool, RenderWalk};

/// One terminal per `Screen`, so the pool identity never changes.
const POOL_GENERATION: u128 = 0;

/// Construction errors from libghostty.
#[derive(Debug, thiserror::Error)]
pub enum ScreenError {
    #[error("libghostty: {0}")]
    Ghostty(#[from] libghostty_vt::Error),
    #[error("synthesis: {0}")]
    Synthesis(#[from] phux_terminal::grid::SynthesisError),
}

/// A self-contained VT oracle (`!Send`: owns a libghostty `Terminal`).
pub struct Screen {
    terminal: GhosttyTerminal<'static>,
    pool: RenderPool<'static>,
    cols: u16,
    n_rows: u16,
}

impl Screen {
    /// A fresh `cols x rows` screen with the client's live scrollback budget.
    pub fn new(cols: u16, rows: u16) -> Result<Self, ScreenError> {
        Self::with_scrollback(cols, rows, 100)
    }

    /// A fresh `cols x rows` screen retaining `lines` of scrollback.
    pub fn with_scrollback(cols: u16, rows: u16, lines: usize) -> Result<Self, ScreenError> {
        let terminal = {
            let mut terminal = GhosttyTerminal::new(cols, rows)?;
            terminal.set_scrollback_max_lines(Some(lines))?;
            terminal
        };
        Ok(Self {
            terminal,
            pool: RenderPool::new()?,
            cols,
            n_rows: rows,
        })
    }

    /// Feed VT bytes; partial escape sequences carry across calls.
    pub fn write(&mut self, bytes: &[u8]) {
        self.terminal.vt_write(bytes);
    }

    /// Row `idx` (0-based), right-trimmed; empty past the viewport.
    pub fn row(&mut self, idx: u16) -> String {
        if idx >= self.n_rows {
            return String::new();
        }
        let rows = self.rows_internal();
        rows.get(usize::from(idx)).cloned().unwrap_or_default()
    }

    /// Every viewport row, right-trimmed.
    pub fn rows(&mut self) -> Vec<String> {
        self.rows_internal()
    }

    /// True if any row's trimmed text contains `needle`.
    pub fn contains(&mut self, needle: &str) -> bool {
        self.rows_internal().iter().any(|r| r.contains(needle))
    }

    /// All rows joined with `\n`.
    pub fn snapshot_text(&mut self) -> String {
        self.rows_internal().join("\n")
    }

    /// The terminal's own `(cols, rows)`.
    pub fn dims(&self) -> Result<(u16, u16), ScreenError> {
        Ok((self.terminal.cols()?, self.terminal.rows()?))
    }

    /// Scrollback rows above the active screen.
    pub fn scrollback_rows(&self) -> Result<usize, ScreenError> {
        Ok(self.terminal.scrollback_rows()?)
    }

    /// Scroll the viewport to the oldest retained row.
    pub fn scroll_to_top(&mut self) {
        assert!(
            self.terminal.scroll_viewport(ScrollViewport::Top).is_ok(),
            "scroll viewport"
        );
    }

    /// Scroll the viewport back to the live screen.
    pub fn scroll_to_bottom(&mut self) {
        assert!(
            self.terminal
                .scroll_viewport(ScrollViewport::Bottom)
                .is_ok(),
            "scroll viewport"
        );
    }

    /// Whether the viewport cell at `(col, row)` carries styling.
    pub fn cell_has_styling(&self, col: u16, row: u16) -> bool {
        self.terminal
            .grid_ref(Point::Viewport(PointCoordinate {
                x: col,
                y: u32::from(row),
            }))
            .and_then(|grid_ref| grid_ref.cell())
            .and_then(|cell| cell.has_styling())
            .unwrap_or(false)
    }

    /// The bytes the server would send to reproduce this viewport.
    pub fn synthesized(&self) -> Result<Vec<u8>, ScreenError> {
        Ok(phux_terminal::grid::synthesize(&self.terminal)?.bytes)
    }

    fn rows_internal(&mut self) -> Vec<String> {
        let Ok(RenderWalk {
            snapshot,
            rows,
            cells,
        }) = self.pool.begin(&self.terminal, POOL_GENERATION)
        else {
            return vec![String::new(); usize::from(self.n_rows)];
        };

        let total_rows = snapshot.rows().unwrap_or(self.n_rows);
        let mut out: Vec<String> = Vec::with_capacity(usize::from(total_rows));

        let Ok(mut row_iter) = rows.update(&snapshot) else {
            return vec![String::new(); usize::from(total_rows)];
        };

        let mut row_index: u16 = 0;
        while let Some(row) = row_iter.next() {
            if row_index >= total_rows {
                break;
            }
            let mut buf = String::with_capacity(usize::from(self.cols));
            let Ok(mut cell_iter) = cells.update(row) else {
                out.push(String::new());
                row_index += 1;
                continue;
            };
            while let Some(cell) = cell_iter.next() {
                // Skip wide-cell tails so a wide glyph is not glyph-plus-space.
                let wide = cell
                    .raw_cell()
                    .and_then(|cell| cell.wide())
                    .unwrap_or(CellWide::Narrow);
                if matches!(wide, CellWide::SpacerTail) {
                    continue;
                }

                let graphemes = cell.graphemes().unwrap_or_default();
                if graphemes.is_empty() {
                    buf.push(' ');
                } else {
                    for ch in graphemes {
                        buf.push(ch);
                    }
                }
            }
            let trimmed = buf.trim_end().to_owned();
            out.push(trimmed);
            row_index += 1;
        }
        while out.len() < usize::from(self.n_rows) {
            out.push(String::new());
        }
        out
    }
}

/// The client kernel's `expect_next_seq` beside a [`Screen`]: every
/// generation is opened by its bootstrap, and every live frame on it is the
/// exact next sequence.
pub struct SeqOracle {
    next: HashMap<(ResourceId, StreamId, BootstrapId), u64>,
    /// Bootstrap generations opened so far; more than one means a resync.
    pub generations: usize,
    /// The terminal the latest bootstrap named.
    pub pane: Option<ResourceId>,
    /// Bootstrap chunks and live output, rendered.
    pub screen: Screen,
}

impl SeqOracle {
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            next: HashMap::new(),
            generations: 0,
            pane: None,
            screen: Screen::new(cols, rows).expect("screen oracle"),
        }
    }

    /// Fold one frame in. Panics on a live sequence gap, on output for a
    /// generation no bootstrap opened, and on the server ending the
    /// subscription (`DETACHED`, `ERROR`) instead of resyncing.
    pub fn apply(&mut self, frame: &FrameKind) {
        match frame {
            FrameKind::BootstrapBegin {
                terminal_id,
                stream_id,
                bootstrap_id,
                base_seq,
                ..
            } => {
                self.pane = Some(terminal_id.clone());
                let key = (terminal_id.clone(), *stream_id, *bootstrap_id);
                self.next.insert(key, base_seq + 1);
                self.generations += 1;
            }
            FrameKind::BootstrapChunk { payload, .. } => self.screen.write(payload),
            FrameKind::ResourceOutput {
                terminal_id,
                stream_id,
                bootstrap_id,
                seq,
                bytes,
            } => {
                let key = (terminal_id.clone(), *stream_id, *bootstrap_id);
                let expected = self
                    .next
                    .get_mut(&key)
                    .unwrap_or_else(|| panic!("seq={seq} for a generation no bootstrap opened"));
                assert_eq!(*seq, *expected, "live sequence gap");
                *expected = seq + 1;
                self.screen.write(bytes);
            }
            FrameKind::Detached { .. } | FrameKind::Error { .. } => {
                panic!("server ended the subscription instead of resyncing: {frame:?}")
            }
            _ => {}
        }
    }
}

impl std::fmt::Debug for Screen {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Screen")
            .field("cols", &self.cols)
            .field("rows", &self.n_rows)
            .finish_non_exhaustive()
    }
}
