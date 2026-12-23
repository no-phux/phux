//! One block on screen: its view, and the terminal that draws it.

use libghostty_vt::Terminal;
use phux_core::block::RunId;
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2::client::ViewOpen;
use phux_protocol::v2::server::{CutBegin, ViewOpened};
use phux_protocol::v2::terminal::{EVENT, SCREEN, VT};
use phux_protocol::v2::{BlockRef, Size, SizeUnit};

use crate::attach::driver::viewport::HOST_CELL_PX_FALLBACK;
use crate::attach::outcome::AttachError;
use crate::attach::render::TerminalRenderer;

/// Most input kept for a view that is not open yet.
const MOST_WAITING: usize = 1024;

/// How far a pane's view is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    /// Asked for, in the request with this number.
    Asked(u32),
    /// Open. `events` is the place of [`EVENT`] in what it takes, if it does.
    Open {
        stream: StreamId,
        events: Option<u16>,
    },
    /// Refused, or over.
    Over,
}

/// What a block is drawn from. It is a new one with every starting picture.
pub(super) struct Picture {
    pub(super) terminal: Terminal<'static>,
    /// Tells it from the one before, for the renderer.
    pub(super) number: u128,
}

pub(super) struct Pane {
    pub(super) view: View,
    /// The run and state of the block when the view was asked for. A view
    /// that is over is asked for again once this changes.
    pub(super) of: (Option<RunId>, bool),
    /// The size the server was told.
    pub(super) size: Size,
    pub(super) shown: Option<Picture>,
    /// A picture that is not all here.
    coming: Option<Picture>,
    pub(super) renderer: TerminalRenderer<'static>,
    /// Why there is nothing to draw.
    pub(super) note: Option<String>,
    /// What was typed before the view was open.
    pub(super) waiting: Vec<InputEvent>,
}

/// So many cells, each this large if the host said so.
pub(super) fn cells((cols, rows): (u16, u16), cell: Option<(u16, u16)>) -> Size {
    Size {
        width: cols.into(),
        height: rows.into(),
        unit: SizeUnit::Cells.into(),
        cell,
    }
}

/// The request for a block's screen.
pub(super) fn open(request_id: u32, block: BlockRef, size: Size) -> ViewOpen {
    ViewOpen {
        request_id,
        caller: None,
        block,
        output: SCREEN.to_owned(),
        formats: vec![VT.to_owned()],
        size: Some(size),
        after_log: None,
        after_run: None,
        after: None,
        only_looks: None,
        asked_by: None,
    }
}

impl Pane {
    pub(super) fn new(
        request: u32,
        of: (Option<RunId>, bool),
        size: Size,
    ) -> Result<Self, AttachError> {
        let renderer = TerminalRenderer::new();
        Ok(Self {
            view: View::Asked(request),
            of,
            size,
            shown: None,
            coming: None,
            renderer: renderer.map_err(|why| AttachError::Terminal(why.to_string()))?,
            note: None,
            waiting: Vec::new(),
        })
    }

    pub(super) fn opened(&mut self, answer: &ViewOpened) {
        let events = answer.input.iter().position(|format| format == EVENT);
        self.view = View::Open {
            stream: answer.stream,
            events: events.and_then(|at| u16::try_from(at).ok()),
        };
    }

    pub(super) fn over(&mut self, why: String) {
        self.view = View::Over;
        self.note = Some(why);
        self.waiting.clear();
    }

    pub(super) fn wait(&mut self, event: InputEvent) {
        if self.waiting.len() < MOST_WAITING {
            self.waiting.push(event);
        }
    }

    pub(super) fn begin(&mut self, cut: &CutBegin, number: u128) -> Result<(), AttachError> {
        let size = cut.size.as_ref().unwrap_or(&self.size);
        let whole = |n: u32| u16::try_from(n).unwrap_or(u16::MAX).max(1);
        let (cols, rows) = (whole(size.width), whole(size.height));
        let (width, height) = size.cell.unwrap_or(HOST_CELL_PX_FALLBACK);
        let mut terminal = Terminal::new(cols, rows)?;
        phux_vt::kitty_replay::configure_terminal_for_kitty_graphics(&mut terminal)?;
        terminal.resize(cols, rows, width.into(), height.into())?;
        self.coming = Some(Picture { terminal, number });
        Ok(())
    }

    /// More of the picture that is coming.
    pub(super) fn part(&mut self, bytes: &[u8]) {
        if let Some(coming) = &mut self.coming {
            coming.terminal.vt_write(bytes);
        }
    }

    /// The picture is all here.
    pub(super) fn ready(&mut self) {
        if let Some(whole) = self.coming.take() {
            self.shown = Some(whole);
        }
    }

    pub(super) fn output(&mut self, bytes: &[u8]) {
        if let Some(shown) = &mut self.shown {
            shown.terminal.vt_write(bytes);
        }
    }

    /// How large what it shows is.
    pub(super) fn extent(&self) -> Option<(u16, u16)> {
        let terminal = &self.shown.as_ref()?.terminal;
        Some((terminal.cols().ok()?, terminal.rows().ok()?))
    }
}
