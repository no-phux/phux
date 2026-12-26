//! One block on screen: what it shows, and what draws that.

use phux_client_core::shown::{Picture, Shown};
use phux_protocol::v2::{Size, SizeUnit};

use crate::attach::outcome::AttachError;
use crate::attach::render::TerminalRenderer;

pub(super) struct Pane {
    pub(super) shown: Shown,
    pub(super) renderer: TerminalRenderer<'static>,
    /// The request to run it again, or to end it, until it is answered.
    pub(super) doing: Option<u32>,
    /// Why that was not done.
    pub(super) trouble: Option<String>,
    /// It copied something that was refused, and the person was told.
    pub(super) was_refused: bool,
    /// What a person should know, on top of what it shows.
    pub(super) note: Option<String>,
    /// Something was drawn on top of it the last time.
    pub(super) covered: bool,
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

impl Pane {
    pub(super) fn new(size: Size) -> Result<Self, AttachError> {
        let renderer = TerminalRenderer::new();
        Ok(Self {
            shown: Shown::new(size),
            renderer: renderer.map_err(|why| AttachError::Terminal(why.to_string()))?,
            doing: None,
            trouble: None,
            was_refused: false,
            note: None,
            covered: false,
        })
    }

    /// The connection is another.
    pub(super) fn unlink(&mut self) {
        self.shown.leave();
        self.shown.waiting();
        self.doing = None;
        self.trouble = None;
    }

    /// Settle what to say on top of it. `state` is about its block. Whether
    /// that is new.
    pub(super) fn notes(&mut self, state: Option<String>) -> bool {
        let shown = &self.shown;
        let over = || shown.why().filter(|_| !shown.is_here()).map(str::to_owned);
        let lost = || shown.lost().map(str::to_owned);
        let note = self.trouble.clone().or(state).or_else(lost).or_else(over);
        let is_new = self.note != note;
        self.note = note;
        is_new
    }

    /// What is to be drawn.
    pub(super) fn seen(&self) -> Option<&Picture> {
        self.shown.seen()
    }

    /// Whether there is all to show of it that comes by itself, if only why
    /// there is no more. What ended has a note before its last picture is here.
    pub(super) const fn is_drawn(&self) -> bool {
        self.shown.is_here() || (self.shown.is_over() && self.note.is_some())
    }
}
