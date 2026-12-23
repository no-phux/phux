//! One block on screen: its view, and the terminal that draws it.

use phux_core::block::RunId;
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2::client::ViewOpen;
use phux_protocol::v2::server::{CutBegin, ViewOpened};
use phux_protocol::v2::terminal::{EVENT, SCREEN, VT};
use phux_protocol::v2::{BlockRef, Size, SizeUnit};

use super::picture::Picture;
use crate::attach::driver::viewport::HOST_CELL_PX_FALLBACK;
use crate::attach::outcome::AttachError;
use crate::attach::render::TerminalRenderer;

/// Most input kept for a view that is not open yet.
const MOST_WAITING: usize = 1024;

/// How far a pane's view is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum View {
    /// Not asked for, or not of this connection.
    None,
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

/// What a view is of: the block's run, and whether it only starts.
pub(super) type Of = (Option<RunId>, bool);

pub(super) struct Pane {
    pub(super) view: View,
    /// What it was when the view was asked for. A view that is over is asked
    /// for again once this changes.
    pub(super) of: Of,
    /// The size the server was told.
    pub(super) size: Size,
    /// What the block shows now, as far as it is here.
    shown: Option<Picture>,
    /// A picture that is not all here.
    coming: Option<Picture>,
    pub(super) renderer: TerminalRenderer<'static>,
    /// Why its view is over.
    why: Option<String>,
    /// The request to run it again, or to end it, until it is answered.
    pub(super) doing: Option<u32>,
    /// Why that was not done.
    pub(super) trouble: Option<String>,
    /// Why something that was typed did not arrive, until more is typed.
    pub(super) lost: Option<String>,
    /// What a person should know, on top of what it shows.
    pub(super) note: Option<String>,
    /// Something was drawn on top of it the last time.
    pub(super) covered: bool,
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
    pub(super) fn new(size: Size) -> Result<Self, AttachError> {
        let renderer = TerminalRenderer::new();
        Ok(Self {
            view: View::None,
            of: (None, false),
            size,
            shown: None,
            coming: None,
            renderer: renderer.map_err(|why| AttachError::Terminal(why.to_string()))?,
            why: None,
            doing: None,
            trouble: None,
            lost: None,
            note: None,
            covered: false,
            waiting: Vec::new(),
        })
    }

    /// Its view is asked for. What it shows stays until there is something
    /// newer.
    pub(super) fn asked(&mut self, request: u32, of: Of, size: Size) {
        self.unlink();
        self.view = View::Asked(request);
        self.of = of;
        self.size = size;
    }

    /// The connection is another, or its view is.
    pub(super) fn unlink(&mut self) {
        self.view = View::None;
        self.coming = None;
        self.why = None;
        self.doing = None;
        self.trouble = None;
        self.lost = None;
        self.waiting.clear();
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
        self.why = Some(why);
        self.coming = None;
        self.waiting.clear();
    }

    /// Settle what to say on top of it. `state` is about its block. Whether
    /// that is new.
    pub(super) fn notes(&mut self, state: Option<String>) -> bool {
        let over = || self.why.clone().filter(|_| self.shown.is_none());
        let lost = || self.lost.clone();
        let note = self.trouble.clone().or(state).or_else(lost).or_else(over);
        let is_new = self.note != note;
        self.note = note;
        is_new
    }

    pub(super) fn wait(&mut self, event: InputEvent) {
        if self.waiting.len() < MOST_WAITING {
            self.waiting.push(event);
        }
    }

    pub(super) fn begin(&mut self, cut: &CutBegin, number: u128) -> Result<(), AttachError> {
        let size = cut.size.as_ref().unwrap_or(&self.size);
        let whole = |n: u32| u16::try_from(n).unwrap_or(u16::MAX).max(1);
        let cell = size.cell.unwrap_or(HOST_CELL_PX_FALLBACK);
        let picture = Picture::new((whole(size.width), whole(size.height)), cell, number)?;
        self.coming = Some(picture);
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

    /// What is to be drawn.
    pub(super) const fn seen(&self) -> Option<&Picture> {
        self.shown.as_ref()
    }

    /// What is to be drawn, and what draws it.
    pub(super) fn drawable(&mut self) -> Option<(&Picture, &mut TerminalRenderer<'static>)> {
        Some((self.shown.as_ref()?, &mut self.renderer))
    }
}
