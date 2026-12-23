//! The local playground terminal, and the grid record both lanes fill. `UniFFI`
//! copies one 36-byte POD array and one UTF-8 arena instead of lowering a record
//! for every viewport cell. A [`TerminalEngine`] has no connection and no
//! runtime session: it is driven by bytes the caller writes.

use std::sync::mpsc::{self, Receiver, Sender};

use libghostty_vt::{
    screen::Screen,
    terminal::{ScrollViewport, Terminal},
};
use phux_client_core::grid::{
    CursorStyle as CoreCursorStyle, GridBuffer, GridDamage, GridProjector,
};
use phux_client_runtime::engine::predict::Predictor;
use phux_client_runtime::publication::{Rgb, Scrollbar};

use crate::projection::grid;

/// An RGB color already resolved through the terminal palette.
#[derive(uniffi::Record, Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl From<libghostty_vt::color::Rgb> for Color {
    fn from(color: libghostty_vt::color::Rgb) -> Self {
        Self {
            r: color.r,
            g: color.g,
            b: color.b,
        }
    }
}

impl From<Rgb> for Color {
    fn from(color: Rgb) -> Self {
        Self {
            r: color.r,
            g: color.g,
            b: color.b,
        }
    }
}

/// The cursor's requested shape.
#[derive(uniffi::Enum, Clone, Copy, Debug, PartialEq, Eq)]
pub enum CursorShape {
    Block,
    Bar,
    Underline,
    BlockHollow,
}

/// Opaque evidence for one exact runtime publication and delivery fence.
/// Acquisition never acknowledges it. Foreign renderers must retain this
/// object with the frame and submit it only after visible, unclipped display.
#[derive(uniffi::Object, Debug, PartialEq, Eq)]
pub struct PresentationReceipt {
    pub(crate) evidence: phux_client_runtime::runtime::PresentationEvidence,
}

/// One immutable projected viewport.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct GridProjection {
    pub cols: u16,
    pub rows: u16,
    /// Concatenated 36-byte `phux_client_core::grid::Cell` records.
    pub cells: Vec<u8>,
    /// Shared arena addressed by every cell's `utf8_offset`/`utf8_len`.
    pub utf8: Vec<u8>,
    pub cursor_col: Option<u16>,
    pub cursor_row: Option<u16>,
    pub cursor_visible: bool,
    pub cursor_shape: CursorShape,
    pub cursor_blinking: bool,
    pub default_fg: Color,
    pub default_bg: Color,
    /// Runtime publication generation; local engines advance on changed grids.
    pub generation: u64,
    /// Rows changed by this generation; all rows for the first/full frame.
    pub dirty_rows: Vec<u16>,
    pub scrollbar: ScrollbarState,
    /// Rows whose line continues on the next row (soft wraps), so a copy
    /// joins them without a newline.
    pub wrapped_rows: Vec<u16>,
    /// Submit to `RemoteClient.acknowledge_presentation` after actual display,
    /// not while acquiring/building/painting a hidden or clipped surface.
    pub presentation_receipt: Option<std::sync::Arc<PresentationReceipt>>,
}

struct EngineInner {
    terminal: Terminal<'static>,
    projector: GridProjector,
    predictor: Predictor,
    generation: u64,
}

enum EngineCommand {
    Mutate(EngineMutation),
    Query(EngineQuery),
}

enum EngineMutation {
    Write(Vec<u8>),
    Resize(u16, u16, Sender<Result<(), EngineError>>),
    Predict(String),
    ClearPredictions,
    Scroll(i64),
    ScrollToBottom,
}

enum EngineQuery {
    IsAltScreen(Sender<bool>),
    Scrollbar(Sender<Result<ScrollbarState, EngineError>>),
    Render(Sender<Result<GridProjection, EngineError>>),
}

/// A live local terminal engine exposed as an opaque handle.
#[derive(uniffi::Object)]
pub struct TerminalEngine {
    commands: Sender<EngineCommand>,
}

#[uniffi::export]
impl TerminalEngine {
    #[uniffi::constructor]
    pub fn new(cols: u16, rows: u16, scrollback: u32) -> Result<std::sync::Arc<Self>, EngineError> {
        let (commands, receiver) = mpsc::channel();
        let (initialized, initialization) = mpsc::channel();
        std::thread::Builder::new()
            .name("phux-engine-owner".to_owned())
            .spawn(move || engine_owner(receiver, initialized, cols, rows, scrollback))
            .map_err(|error| EngineError::Engine(format!("owner thread: {error}")))?;
        initialization.recv().map_err(|_| {
            EngineError::Engine("owner thread stopped during initialization".to_owned())
        })??;
        Ok(std::sync::Arc::new(Self { commands }))
    }

    pub fn write(&self, bytes: Vec<u8>) {
        let _ = self
            .commands
            .send(EngineCommand::Mutate(EngineMutation::Write(bytes)));
    }

    pub fn resize(&self, cols: u16, rows: u16) -> Result<(), EngineError> {
        self.request(|reply| EngineCommand::Mutate(EngineMutation::Resize(cols, rows, reply)))?
    }

    pub fn predict_text(&self, text: String) {
        let _ = self
            .commands
            .send(EngineCommand::Mutate(EngineMutation::Predict(text)));
    }

    pub fn clear_predictions(&self) {
        let _ = self
            .commands
            .send(EngineCommand::Mutate(EngineMutation::ClearPredictions));
    }

    pub fn scroll_viewport(&self, delta: i64) {
        let _ = self
            .commands
            .send(EngineCommand::Mutate(EngineMutation::Scroll(delta)));
    }

    pub fn is_alt_screen(&self) -> bool {
        self.request(|reply| EngineCommand::Query(EngineQuery::IsAltScreen(reply)))
            .unwrap_or(false)
    }

    pub fn scroll_to_bottom(&self) {
        let _ = self
            .commands
            .send(EngineCommand::Mutate(EngineMutation::ScrollToBottom));
    }

    pub fn scrollbar(&self) -> Result<ScrollbarState, EngineError> {
        self.request(|reply| EngineCommand::Query(EngineQuery::Scrollbar(reply)))?
    }

    pub fn render_grid(&self) -> Result<GridProjection, EngineError> {
        self.request(|reply| EngineCommand::Query(EngineQuery::Render(reply)))?
    }
}

impl TerminalEngine {
    fn request<T>(
        &self,
        command: impl FnOnce(Sender<T>) -> EngineCommand,
    ) -> Result<T, EngineError> {
        let (reply, response) = mpsc::channel();
        self.commands
            .send(command(reply))
            .map_err(|_| EngineError::Engine("owner thread stopped".to_owned()))?;
        response
            .recv()
            .map_err(|_| EngineError::Engine("owner thread stopped".to_owned()))
    }
}

fn engine_owner(
    commands: Receiver<EngineCommand>,
    initialized: Sender<Result<(), EngineError>>,
    cols: u16,
    rows: u16,
    scrollback: u32,
) {
    let mut engine = match EngineInner::new(cols, rows, scrollback) {
        Ok(engine) => engine,
        Err(error) => {
            let _ = initialized.send(Err(error));
            return;
        }
    };
    if initialized.send(Ok(())).is_err() {
        return;
    }
    while let Ok(command) = commands.recv() {
        engine.apply(command);
    }
}

impl EngineInner {
    fn new(cols: u16, rows: u16, scrollback: u32) -> Result<Self, EngineError> {
        let mut terminal = Terminal::new(cols.max(1), rows.max(1))
            .map_err(|error| EngineError::Engine(format!("terminal_new: {error:?}")))?;
        terminal
            .set_scrollback_max_lines(Some(scrollback as usize))
            .map_err(|error| EngineError::Engine(format!("scrollback_max_lines: {error:?}")))?;
        terminal
            // The row limit is the cap; without this the engine's default
            // byte cap cuts history short of it.
            .set_scrollback_max_bytes(Some(if scrollback == 0 { 0 } else { usize::MAX }))
            .map_err(|error| EngineError::Engine(format!("scrollback_max_bytes: {error:?}")))?;
        let predictor = Predictor::new(cols, rows);
        Ok(Self {
            terminal,
            projector: GridProjector::new()
                .map_err(|error| EngineError::Engine(error.to_string()))?,
            predictor,
            generation: 0,
        })
    }

    fn apply(&mut self, command: EngineCommand) {
        match command {
            EngineCommand::Mutate(command) => self.mutate(command),
            EngineCommand::Query(command) => self.query(command),
        }
    }

    fn mutate(&mut self, command: EngineMutation) {
        match command {
            EngineMutation::Write(bytes) => self.terminal.vt_write(&bytes),
            EngineMutation::Resize(cols, rows, reply) => {
                self.predictor.set_viewport(cols, rows);
                let result = self
                    .terminal
                    .resize(cols.max(1), rows.max(1), 0, 0)
                    .map_err(|error| EngineError::Engine(format!("resize: {error:?}")));
                let _ = reply.send(result);
            }
            EngineMutation::Predict(text) => self.predict(&text),
            EngineMutation::ClearPredictions => self.predictor.clear(),
            EngineMutation::Scroll(delta) => {
                // An unscrollable viewport leaves nothing to do.
                let _ = self.terminal.scroll_viewport(ScrollViewport::Delta(
                    isize::try_from(delta).unwrap_or_else(|_| {
                        if delta.is_negative() {
                            isize::MIN
                        } else {
                            isize::MAX
                        }
                    }),
                ));
            }
            EngineMutation::ScrollToBottom => {
                let _ = self.terminal.scroll_viewport(ScrollViewport::Bottom);
            }
        }
    }

    /// Queue predictions for committed `text` at the terminal's cursor.
    fn predict(&mut self, text: &str) {
        let cursor = (
            self.terminal.cursor_x().unwrap_or(0),
            self.terminal.cursor_y().unwrap_or(0),
        );
        let alternate = is_alt_screen(&self.terminal);
        self.predictor
            .predict_text(text, cursor, alternate, monotonic_ms());
    }

    fn query(&mut self, command: EngineQuery) {
        match command {
            EngineQuery::IsAltScreen(reply) => {
                let _ = reply.send(is_alt_screen(&self.terminal));
            }
            EngineQuery::Scrollbar(reply) => {
                let result = scrollbar(&self.terminal);
                let _ = reply.send(result);
            }
            EngineQuery::Render(reply) => {
                let _ = reply.send(self.render());
            }
        }
    }

    fn render(&mut self) -> Result<GridProjection, EngineError> {
        // This engine owns one `Terminal` for its life, so the pool's
        // identity token is constant. A resize still rebuilds the trio
        // inside `project`.
        let snapshot = self
            .projector
            .project(&self.terminal, 0)
            .map_err(|error| EngineError::Engine(error.to_string()))?;
        let cols = snapshot.cols;
        let rows = snapshot.rows;
        let mut cursor = snapshot.cursor;
        let colors = snapshot.colors.clone();
        let damage = snapshot.damage;
        let alternate = is_alt_screen(&self.terminal);
        let now = monotonic_ms();
        // Nothing pending: encode the borrowed cells. `apply` still syncs the
        // viewport and screen, and it does not read the buffer in that case.
        // A pending guess mutates a copy, then that copy is encoded.
        let (cells, utf8) = if self.predictor.pending_len() == 0 {
            let mut unused = GridBuffer::default();
            self.predictor
                .apply(cols, rows, alternate, &mut cursor, &mut unused, now);
            (
                grid::encode_cells(&snapshot.buffer.cells),
                snapshot.buffer.utf8.clone(),
            )
        } else {
            let mut buffer = GridBuffer {
                cells: snapshot.buffer.cells.clone(),
                utf8: snapshot.buffer.utf8.clone(),
                ..GridBuffer::default()
            };
            self.predictor
                .apply(cols, rows, alternate, &mut cursor, &mut buffer, now);
            let GridBuffer { cells, utf8, .. } = buffer;
            (grid::encode_cells(&cells), utf8)
        };
        let row_dirty = &snapshot.buffer.row_dirty;
        if damage != GridDamage::Clean {
            self.generation = self.generation.wrapping_add(1).max(1);
        }
        Ok(GridProjection {
            cols,
            presentation_receipt: None,
            rows,
            cells,
            utf8,
            cursor_col: cursor.visible.then_some(cursor.col),
            cursor_row: cursor.visible.then_some(cursor.row),
            cursor_visible: cursor.visible,
            cursor_shape: cursor_shape(cursor.style),
            cursor_blinking: cursor.blinking,
            default_fg: Color::from(colors.foreground),
            default_bg: Color::from(colors.background),
            generation: self.generation,
            dirty_rows: row_dirty
                .iter()
                .enumerate()
                .filter(|(_, dirty)| **dirty)
                .filter_map(|(row, _)| u16::try_from(row).ok())
                .collect(),
            scrollbar: scrollbar(&self.terminal)?,
            wrapped_rows: rows_set(&snapshot.buffer.row_wrapped),
        })
    }
}

fn cursor_shape(style: CoreCursorStyle) -> CursorShape {
    match style {
        CoreCursorStyle::Block => CursorShape::Block,
        CoreCursorStyle::Underline => CursorShape::Underline,
        CoreCursorStyle::BlockHollow => CursorShape::BlockHollow,
        CoreCursorStyle::Bar => CursorShape::Bar,
    }
}

/// Copy one published frame into the record `UniFFI` carries; Swift and
/// Kotlin cannot borrow it.
pub(crate) fn grid_projection(view: &grid::GridView<'_>, dirty_rows: Vec<u16>) -> GridProjection {
    GridProjection {
        cols: view.cols,
        presentation_receipt: None,
        rows: view.rows,
        cells: grid::encode_cells(view.cells),
        utf8: view.utf8.to_vec(),
        cursor_col: view.cursor.visible.then_some(view.cursor.col),
        cursor_row: view.cursor.visible.then_some(view.cursor.row),
        cursor_visible: view.cursor.visible,
        cursor_shape: cursor_shape(view.cursor.style),
        cursor_blinking: view.cursor.blinking,
        default_fg: view.default_fg.into(),
        default_bg: view.default_bg.into(),
        generation: view.generation,
        dirty_rows,
        scrollbar: scrollbar_state(view.scrollbar),
        wrapped_rows: rows_set(view.row_wrapped),
    }
}

/// The row numbers whose flag is set.
fn rows_set(flags: &[bool]) -> Vec<u16> {
    flags
        .iter()
        .enumerate()
        .filter(|(_, set)| **set)
        .filter_map(|(row, _)| u16::try_from(row).ok())
        .collect()
}

/// Copy one scrollbar reading.
pub(crate) const fn scrollbar_state(bar: Scrollbar) -> ScrollbarState {
    ScrollbarState {
        total: bar.total,
        offset: bar.offset,
        len: bar.len,
    }
}

#[derive(uniffi::Error, Debug, thiserror::Error)]
pub enum EngineError {
    #[error("engine error: {0}")]
    Engine(String),
}

#[derive(uniffi::Record, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScrollbarState {
    pub total: u64,
    pub offset: u64,
    pub len: u64,
}

fn is_alt_screen(terminal: &Terminal<'static>) -> bool {
    matches!(terminal.active_screen(), Ok(Screen::Alternate))
}

/// Milliseconds since this process first asked: the predictor's clock.
fn monotonic_ms() -> u64 {
    use std::sync::OnceLock;
    use std::time::Instant;
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    u64::try_from(EPOCH.get_or_init(Instant::now).elapsed().as_millis()).unwrap_or(u64::MAX)
}

fn scrollbar(terminal: &Terminal<'static>) -> Result<ScrollbarState, EngineError> {
    terminal
        .scrollbar()
        .map(|bar| ScrollbarState {
            total: bar.total,
            offset: bar.offset,
            len: bar.len,
        })
        .map_err(|error| EngineError::Engine(format!("scrollbar: {error:?}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(projection: &GridProjection, index: usize) -> &str {
        let start = index * 36;
        let offset = u32::from_ne_bytes(projection.cells[start..start + 4].try_into().unwrap());
        let len = u16::from_ne_bytes(projection.cells[start + 4..start + 6].try_into().unwrap());
        std::str::from_utf8(&projection.utf8[offset as usize..offset as usize + usize::from(len)])
            .unwrap()
    }

    #[test]
    fn shared_cells_cross_as_the_pinned_layout() {
        let engine = TerminalEngine::new(20, 3, 0).expect("engine");
        engine.write(b"\x1b[31mhi\x1b[0m".to_vec());
        let grid = engine.render_grid().expect("grid");
        assert_eq!(grid.cells.len(), 20 * 3 * 36);
        assert_eq!(text(&grid, 0), "h");
        assert_eq!(text(&grid, 1), "i");
        assert_eq!(grid.generation, 1);
    }

    /// History is kept up to the row limit asked for, not the engine's
    /// default byte cap.
    #[test]
    fn scrollback_keeps_the_rows_it_was_asked_for() {
        let engine = TerminalEngine::new(80, 24, 2000).expect("engine");
        for n in 0..1200 {
            engine.write(format!("line {n}\r\n").into_bytes());
        }
        let bar = engine.scrollbar().expect("scrollbar");
        assert!(bar.total - bar.len >= 1000, "{bar:?}");
    }

    #[test]
    fn soft_wrapped_rows_cross_so_a_copy_can_join_them() {
        let engine = TerminalEngine::new(6, 3, 0).expect("engine");
        engine.write(b"abcdefghij\r\nk".to_vec());
        let grid = engine.render_grid().expect("grid");
        assert_eq!(grid.wrapped_rows, [0]);
    }

    #[test]
    fn predictive_echo_updates_the_pod_arena() {
        let engine = TerminalEngine::new(20, 4, 0).expect("engine");
        let grid = || engine.render_grid().expect("grid");
        engine.write(b"$ ".to_vec());
        let _ = grid();
        // A guess draws only once the program has echoed one.
        engine.predict_text("l".to_owned());
        assert_eq!(text(&grid(), 2), "");
        engine.write(b"l".to_vec());
        let _ = grid();
        engine.predict_text("s".to_owned());
        let grid = grid();
        assert_eq!(text(&grid, 2), "l");
        assert_eq!(text(&grid, 3), "s");
    }
}
