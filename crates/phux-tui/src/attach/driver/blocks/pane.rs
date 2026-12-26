//! One block on screen: its view, and the terminal that draws it.

use phux_client_core::engine::ClipboardText;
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
use crate::render::overlay::copy_mode::FAR;

/// Most input kept for a view that is not open yet.
pub(super) const MOST_WAITING: usize = 1024;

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

/// Where the person wants to be in a picture with more history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Then {
    /// Where they are.
    Stay,
    Top,
}

pub(super) struct Pane {
    pub(super) view: View,
    /// What it was when the view was asked for. A view that is over is asked
    /// for again once this changes.
    pub(super) of: Of,
    /// The size the server was told.
    pub(super) size: Size,
    /// What the block shows now, as far as it is here.
    shown: Option<Picture>,
    /// An older picture that the person still reads in.
    back: Option<Picture>,
    /// A picture that is not all here.
    coming: Option<Picture>,
    /// How many lines further down everything is since this was last 0: a
    /// newer picture may have more before it.
    pub(super) moved: i64,
    /// A picture with all history is asked for.
    older: Option<Then>,
    pub(super) renderer: TerminalRenderer<'static>,
    /// Why its view is over.
    why: Option<String>,
    /// The request to run it again, or to end it, until it is answered.
    pub(super) doing: Option<u32>,
    /// Why that was not done.
    pub(super) trouble: Option<String>,
    /// Why something that was typed did not arrive, until more is typed.
    pub(super) lost: Option<String>,
    /// It copied something that was refused, and the person was told.
    pub(super) was_refused: bool,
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
pub(super) fn open(request_id: u32, block: BlockRef, size: Size, only_looks: bool) -> ViewOpen {
    ViewOpen {
        request_id,
        caller: None,
        block,
        output: SCREEN.to_owned(),
        formats: vec![VT.to_owned()],
        size: (!only_looks).then_some(size),
        scale: None,
        after_log: None,
        after_run: None,
        after: None,
        only_looks: only_looks.then_some(true),
        up: None,
        answers: None,
        gives_way: None,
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
            back: None,
            coming: None,
            moved: 0,
            older: None,
            renderer: renderer.map_err(|why| AttachError::Terminal(why.to_string()))?,
            why: None,
            doing: None,
            trouble: None,
            lost: None,
            was_refused: false,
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
        self.older = None;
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
        self.older = None;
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
        let mut picture = Picture::new((whole(size.width), whole(size.height)), cell, number)?;
        picture.leaves_out = cut.leaves_out == Some(true);
        self.coming = Some(picture);
        Ok(())
    }

    /// More of the picture that is coming.
    pub(super) fn part(&mut self, bytes: &[u8]) {
        if let Some(coming) = &mut self.coming {
            coming.terminal.vt_write(bytes);
        }
    }

    /// The picture is all here. Someone who reads back goes on where they
    /// were.
    pub(super) fn ready(&mut self) {
        let Some(mut new) = self.coming.take() else {
            return;
        };
        new.complete();
        // Until then it is one that was drawn for another reason.
        let is_answer = new.is_deep || !new.leaves_out;
        let older = self.older.take_if(|_| is_answer);
        let old = self.back.take().or_else(|| self.shown.take());
        if let Some(old) = old {
            match older {
                _ if !old.is_back() => {}
                Some(_) => new.go_where(&old),
                // It has less history than the one they read in.
                None if old.extent() == new.extent() => {
                    self.back = Some(old);
                    self.shown = Some(new);
                    return;
                }
                None => new.go_back(old.below()),
            }
            self.moved += new.first() - old.first();
            if older == Some(Then::Top) && old.is_back() {
                new.top();
            }
        }
        self.shown = Some(new);
    }

    pub(super) fn output(&mut self, bytes: &[u8]) {
        if let Some(shown) = &mut self.shown {
            shown.terminal.vt_write(bytes);
        }
    }

    /// What its program copied since the last call.
    pub(super) fn copied(&self) -> Option<ClipboardText> {
        self.shown.as_ref()?.copied.take()
    }

    /// What is to be drawn.
    pub(super) fn seen(&self) -> Option<&Picture> {
        self.back.as_ref().or(self.shown.as_ref())
    }

    /// Whether there is all to show of it that comes by itself, if only why
    /// there is no more. What ended has a note before its last picture is here.
    pub(super) const fn is_drawn(&self) -> bool {
        let is_all = matches!(self.view, View::None | View::Over);
        self.shown.is_some() || (is_all && self.note.is_some())
    }

    /// What is to be drawn, and what draws it.
    pub(super) fn drawable(&mut self) -> Option<(&Picture, &mut TerminalRenderer<'static>)> {
        let picture = self.back.as_ref().or(self.shown.as_ref())?;
        Some((picture, &mut self.renderer))
    }

    /// Move through its history, up when it is less than 0. Whether there may
    /// be more than is here, and it is to be asked for.
    pub(super) fn scroll(&mut self, lines: isize) -> bool {
        let Some(seen) = self.back.as_mut().or(self.shown.as_mut()) else {
            return false;
        };
        let to_top = lines <= -FAR;
        if to_top {
            seen.top();
        } else {
            seen.scroll(lines);
        }
        let is_back = seen.is_back();
        let is_at_top = lines < 0 && seen.is_at_top();
        if !is_back {
            self.back = None;
        }
        if to_top && self.older.is_some() {
            self.older = Some(Then::Top);
        }
        is_at_top && self.want_older(if to_top { Then::Top } else { Then::Stay })
    }

    /// Want the lines that are older than what is here. Whether they are to be
    /// asked for: not when there are none, or they are on their way.
    pub(super) fn want_older(&mut self, then: Then) -> bool {
        let is_open = matches!(self.view, View::Open { .. });
        let may_come = self
            .seen()
            .is_some_and(|seen| seen.leaves_out && !seen.is_deep && !seen.is_other_screen());
        let wants = is_open && may_come && self.older.is_none();
        if wants {
            self.older = Some(then);
        }
        wants
    }

    /// Whether older lines are on their way.
    pub(super) const fn waits_for_older(&self) -> bool {
        self.older.is_some()
    }

    /// Back to what it shows now. Whether it was elsewhere.
    pub(super) fn come_back(&mut self) -> bool {
        let was_back = self.seen().is_some_and(Picture::is_back);
        self.back = None;
        // What is on its way may come. It is no longer read in.
        if let Some(shown) = &mut self.shown {
            shown.bottom();
        }
        was_back
    }
}
