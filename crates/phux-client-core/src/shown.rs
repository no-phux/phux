//! What one block shows, in an engine that a client draws from.
//!
//! A [`Shown`] is a client's view of one block over protocol 2. It asks for
//! the view, takes what the server sends of it, and keeps where the person
//! reads in its history. It sends nothing itself: what it returns goes to the
//! server. The terminal client has one for each pane, a phone for what is on
//! its screen.
//!
//! Each [`fit`](Shown::fit) says whether to ask for the view or to say its
//! size. Every message of the server goes to [`hear`](Shown::hear), typing
//! through [`put`](Shown::put), and [`seen`](Shown::seen) is what to draw.
//!
//! A block whose output is not a terminal's is refused with a reason
//! ([`why`](Shown::why)), and nothing is seen. [`crate::blocks::card`] says
//! what to draw for it.

use libghostty_vt::Error;
use phux_core::block::{BlockKey, RunId, RunState};
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2::client::{Act, Resize, ViewClose, ViewOpen, ViewUp};
use phux_protocol::v2::server::{CutBegin, EndWhy, ToClient, ViewOpened};
use phux_protocol::v2::terminal::{EVENT, SCREEN, VT, act_of, event_bytes, older_bytes};
use phux_protocol::v2::{self as wire, BlockRef, Data, Size};

use crate::blocks::SessionView;
use crate::engine::ClipboardText;
use crate::engine::ghostty::{TerminalTheme, apply_terminal_theme};

mod chosen;
mod copied;
mod found;
mod picture;

pub use chosen::Letter;
pub use found::Match;
pub use picture::Picture;

/// Most input kept for a view that is not open yet.
pub const MOST_WAITING: usize = 1024;

/// How large a cell is, in pixels, where nobody says.
const CELL: (u16, u16) = (8, 16);

/// How far a view is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum View {
    /// Not asked for, or not of this connection.
    None,
    /// Asked for, in the request with this number.
    Asked(u32),
    /// Open. `events` is the place of [`EVENT`] in what it takes, if it does.
    Open {
        stream: StreamId,
        events: Option<u16>,
        run: wire::RunId,
    },
    /// Refused, or over.
    Over,
}

/// What a view is of: a run of its block, and whether that only starts. A view
/// that is over is asked for again once this changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Of {
    /// The run, if there is one.
    pub run: Option<RunId>,
    /// Whether it only starts.
    pub starts: bool,
}

impl Of {
    /// What a view of the block would be of now.
    #[must_use]
    pub fn now(view: &SessionView, block: BlockKey) -> Self {
        let run = view.block(block).and_then(|block| block.run.as_ref());
        // A block that is about to start has nothing to look at.
        let starts = run.is_none_or(|run| run.state == RunState::Starting);
        let run = run.map(|run| run.id);
        Self { run, starts }
    }
}

/// What the server is to be told, so that a view fits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Fit {
    /// Nothing.
    Fits,
    /// The view is to be asked for, with [`Shown::open`].
    Open,
    /// The view has another size.
    Resize(Resize),
}

/// What a message was for a view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// It is not about this view. A [`ViewOpened`] that is about none is of a
    /// view that nobody wants any more, and is to be closed.
    Other,
    /// There is nothing new to draw.
    Quiet,
    /// The view is open. What was typed before that is to be sent, once it
    /// has the size it should have ([`Shown::waiting`]).
    Opened,
    /// There is something to draw.
    Draw,
}

/// What became of something typed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Put {
    /// It is to be sent.
    Send(Typed),
    /// It is kept until the view is open.
    Waits,
    /// It goes nowhere: there is no view, it takes no such input, or too much
    /// waits.
    Nowhere,
}

/// What an `INPUT` says, but for its number, and what a `SEND_INPUT` needs: the
/// run, and the bytes in the format [`EVENT`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Typed {
    /// The view.
    pub stream: StreamId,
    /// The run that the view shows, which it was typed for.
    pub run: wire::RunId,
    /// What kind of input it is.
    pub act: Act,
    /// The place of its format in what the view takes.
    pub format: u16,
    /// The input.
    pub bytes: Data,
}

/// Where the person wants to be in a picture with more history.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Then {
    /// Where they are.
    Stay,
    Top,
}

/// One block on screen: its view, and the engine that it fills.
#[derive(Debug)]
pub struct Shown {
    view: View,
    /// What it was when the view was asked for.
    of: Of,
    /// The size the server was told.
    size: Size,
    theme: Option<TerminalTheme>,
    /// What the block shows now, as far as it is here.
    now: Option<Picture>,
    /// An older picture that the person still reads in.
    back: Option<Picture>,
    /// A picture that is not all here.
    coming: Option<Picture>,
    moved: i64,
    /// A picture with all history is asked for.
    older: Option<Then>,
    /// Why its view is over.
    why: Option<String>,
    /// Why something that was typed did not arrive, until more is typed.
    lost: Option<String>,
    /// What was typed before the view was open.
    waiting: Vec<InputEvent>,
    /// The run that this was typed for, if one was there.
    typed_for: Option<RunId>,
}

impl Shown {
    /// A block that shows nothing yet.
    #[must_use]
    pub const fn new(size: Size) -> Self {
        Self {
            view: View::None,
            of: Of {
                run: None,
                starts: false,
            },
            size,
            theme: None,
            now: None,
            back: None,
            coming: None,
            moved: 0,
            older: None,
            why: None,
            lost: None,
            waiting: Vec::new(),
            typed_for: None,
        }
    }

    /// Draw what the program gives no color of its own in those of a theme, or
    /// in the engine's.
    ///
    /// # Errors
    ///
    /// The engine does not take them.
    pub fn dress(&mut self, theme: Option<&TerminalTheme>) -> Result<(), Error> {
        self.theme = theme.copied();
        let pictures = [&mut self.now, &mut self.back, &mut self.coming];
        for picture in pictures.into_iter().flatten() {
            apply_terminal_theme(picture.terminal_mut(), theme)?;
        }
        Ok(())
    }

    /// See that there is a view, of this size.
    pub fn fit(&mut self, size: &Size, of: Of) -> Fit {
        match self.view {
            View::Open { stream, .. } if self.size != *size => {
                self.size = size.clone();
                let size = size.clone();
                Fit::Resize(Resize {
                    stream,
                    size,
                    scale: None,
                })
            }
            // A view that is only asked for gets its size when it opens.
            View::Open { .. } | View::Asked(_) => Fit::Fits,
            View::Over if self.of == of => Fit::Fits,
            View::None | View::Over => {
                self.size = size.clone();
                self.of = of;
                Fit::Open
            }
        }
    }

    /// The request for the view. What is seen stays until there is something
    /// newer. The caller may change how the view sizes its block.
    pub fn open(&mut self, request_id: u32, block: BlockRef) -> ViewOpen {
        self.leave();
        self.view = View::Asked(request_id);
        ViewOpen {
            request_id,
            caller: None,
            block,
            output: SCREEN.to_owned(),
            formats: vec![VT.to_owned()],
            size: Some(self.size.clone()),
            after_log: None,
            after_run: None,
            after: None,
            only_looks: None,
            up: None,
            answers: None,
            scale: None,
            gives_way: None,
            asked_by: None,
        }
    }

    /// Have no view any more: nobody looks, or the connection is gone. What is
    /// seen stays, and what waits to be sent, if the same run is still there
    /// when the view opens again. What is returned closes the view
    /// if there is still a connection.
    pub fn leave(&mut self) -> Option<ViewClose> {
        let stream = self.stream();
        self.view = View::None;
        self.coming = None;
        self.older = None;
        self.why = None;
        self.lost = None;
        stream.map(|stream| ViewClose { stream })
    }

    /// The view, once it is open.
    #[must_use]
    pub const fn stream(&self) -> Option<StreamId> {
        match self.view {
            View::Open { stream, .. } => Some(stream),
            View::None | View::Asked(_) | View::Over => None,
        }
    }

    /// Whether nothing more comes by itself: there is no view.
    #[must_use]
    pub const fn is_over(&self) -> bool {
        matches!(self.view, View::None | View::Over)
    }

    /// Take a message of the server, if it is about this view.
    ///
    /// # Errors
    ///
    /// The engine can't be made.
    pub fn hear(&mut self, message: &ToClient) -> Result<Heard, Error> {
        let on = match message {
            ToClient::ViewOpened(answer) if self.view == View::Asked(answer.request_id) => {
                self.opened(answer);
                return Ok(Heard::Opened);
            }
            ToClient::Failed(failed) if failed.request_id.map(View::Asked) == Some(self.view) => {
                self.over(failed.message.clone());
                return Ok(Heard::Draw);
            }
            ToClient::CutBegin(cut) => cut.stream,
            ToClient::CutChunk(part) => part.stream,
            ToClient::CutReady(cut) => cut.stream,
            ToClient::Output(output) => output.stream,
            ToClient::ViewRefused(refused) => refused.stream,
            ToClient::ViewEnd(end) => end.stream,
            _ => return Ok(Heard::Other),
        };
        if self.stream() != Some(on) {
            return Ok(Heard::Other);
        }
        match message {
            ToClient::CutBegin(cut) => {
                self.begin(cut)?;
                return Ok(Heard::Quiet);
            }
            ToClient::CutChunk(part) => {
                if let Some(coming) = &mut self.coming {
                    coming.write(&part.bytes.0);
                }
                return Ok(Heard::Quiet);
            }
            ToClient::CutReady(_) => self.ready()?,
            ToClient::Output(output) => {
                if let Some(now) = &mut self.now {
                    now.write(&output.bytes.0);
                }
            }
            ToClient::ViewRefused(refused) if refused.input.is_some() => {
                let why = &refused.message;
                self.lost = Some(format!("Not all that was typed arrived: {why}."));
            }
            ToClient::ViewEnd(end) => {
                let why = end.message.clone();
                self.over(why.unwrap_or_else(|| over(end.why).to_owned()));
            }
            _ => return Ok(Heard::Quiet),
        }
        Ok(Heard::Draw)
    }

    fn opened(&mut self, answer: &ViewOpened) {
        let events = answer.input.iter().position(|format| format == EVENT);
        self.view = View::Open {
            stream: answer.stream,
            events: events.and_then(|at| u16::try_from(at).ok()),
            run: answer.run,
        };
        let typed_for = self.typed_for.take();
        if typed_for.is_some_and(|run| run.get() != answer.run.0) && !self.waiting.is_empty() {
            self.waiting.clear();
            self.lost = Some("What was typed did not arrive: its program ended.".to_owned());
        }
    }

    fn over(&mut self, why: String) {
        self.view = View::Over;
        self.why = Some(why);
        self.coming = None;
        self.older = None;
        self.waiting.clear();
    }

    fn begin(&mut self, cut: &CutBegin) -> Result<(), Error> {
        let size = cut.size.as_ref().unwrap_or(&self.size);
        let whole = |n: u32| u16::try_from(n).unwrap_or(u16::MAX).max(1);
        let cell = size.cell.unwrap_or(CELL);
        let mut picture = Picture::new((whole(size.width), whole(size.height)), cell)?;
        if let Some(theme) = &self.theme {
            apply_terminal_theme(picture.terminal_mut(), Some(theme))?;
        }
        picture.leaves_out = cut.leaves_out == Some(true);
        self.coming = Some(picture);
        Ok(())
    }

    /// The picture is all here. Someone who reads back goes on where they
    /// were.
    fn ready(&mut self) -> Result<(), Error> {
        let Some(mut new) = self.coming.take() else {
            return Ok(());
        };
        new.complete()?;
        // Until then it is one that was drawn for another reason.
        let is_answer = new.is_deep || !new.leaves_out;
        let older = self.older.take_if(|_| is_answer);
        let old = self.back.take().or_else(|| self.now.take());
        if let Some(old) = old {
            match older {
                _ if !old.is_back() => {}
                Some(_) => new.go_where(&old),
                // It has less history than the one they read in.
                None if old.extent() == new.extent() => {
                    new.scrolled = old.scrolled;
                    self.back = Some(old);
                    self.now = Some(new);
                    return Ok(());
                }
                None => new.go_back(old.below()),
            }
            self.moved += new.first() - old.first();
            new.scrolled = old.scrolled;
            if older == Some(Then::Top) && old.is_back() {
                new.top();
            }
        }
        self.now = Some(new);
        Ok(())
    }

    /// Give the block input.
    pub fn put(&mut self, event: InputEvent) -> Put {
        self.lost = None;
        match self.view {
            View::Asked(_) if self.waiting.len() < MOST_WAITING => {
                if self.waiting.is_empty() {
                    self.typed_for = self.of.run;
                }
                self.waiting.push(event);
                Put::Waits
            }
            View::Open {
                stream,
                events: Some(format),
                run,
            } => Put::Send(Typed {
                stream,
                run,
                act: act_of(&event),
                format,
                bytes: Data(event_bytes(&event)),
            }),
            View::Asked(_) | View::Open { .. } | View::None | View::Over => Put::Nowhere,
        }
    }

    /// What was typed before the view was open and was never sent. It does not
    /// wait any longer.
    pub fn waiting(&mut self) -> Vec<InputEvent> {
        std::mem::take(&mut self.waiting)
    }

    /// Why the view is over, in the server's words.
    #[must_use]
    pub fn why(&self) -> Option<&str> {
        self.why.as_deref()
    }

    /// Why something that was typed did not arrive, until more is typed.
    #[must_use]
    pub fn lost(&self) -> Option<&str> {
        self.lost.as_deref()
    }

    /// What its program copied since the last call.
    #[must_use]
    pub fn copied(&self) -> Option<ClipboardText> {
        self.now.as_ref()?.copied()
    }

    /// Whether what the block shows now is here.
    #[must_use]
    pub const fn is_here(&self) -> bool {
        self.now.is_some()
    }

    /// What is to be drawn.
    #[must_use]
    pub fn seen(&self) -> Option<&Picture> {
        self.back.as_ref().or(self.now.as_ref())
    }

    /// How many lines further down everything is since the last call: a newer
    /// picture may have more before it.
    pub const fn moved(&mut self) -> i64 {
        std::mem::replace(&mut self.moved, 0)
    }

    /// Move through its history, up when `lines` is less than 0. What is
    /// returned asks for lines that are older than what is here.
    pub fn scroll(&mut self, lines: isize) -> Option<ViewUp> {
        self.go(lines < 0, Then::Stay, |seen| seen.scroll(lines))
    }

    /// Go to its oldest line, as [`Self::scroll`] does.
    pub fn scroll_to_top(&mut self) -> Option<ViewUp> {
        self.go(true, Then::Top, Picture::top)
    }

    fn go(&mut self, is_up: bool, then: Then, go: impl FnOnce(&mut Picture)) -> Option<ViewUp> {
        let seen = self.back.as_mut().or(self.now.as_mut())?;
        go(seen);
        let is_at_top = is_up && seen.is_at_top();
        if !seen.is_back() {
            self.drop_back();
        }
        if then == Then::Top && self.older.is_some() {
            self.older = Some(Then::Top);
        }
        is_at_top.then(|| self.want_older(then)).flatten()
    }

    /// Ask for the lines that are older than what is here, to search in them.
    /// `None` when there are none, or they are on their way.
    pub fn ask_for_older(&mut self) -> Option<ViewUp> {
        self.want_older(Then::Stay)
    }

    /// What was read in is at its end: go on with what the block shows now.
    fn drop_back(&mut self) {
        if let Some((back, now)) = self.back.take().zip(self.now.as_mut()) {
            now.scrolled = back.scrolled;
        }
    }

    fn want_older(&mut self, then: Then) -> Option<ViewUp> {
        let stream = self.stream()?;
        let seen = self.seen()?;
        let may_come = seen.leaves_out && !seen.is_deep && !seen.is_other_screen();
        if !may_come || self.older.is_some() {
            return None;
        }
        self.older = Some(then);
        let bytes = Data(older_bytes(0));
        Some(ViewUp { stream, bytes })
    }

    /// Whether older lines are on their way.
    #[must_use]
    pub const fn waits_for_older(&self) -> bool {
        self.older.is_some()
    }

    /// Back to what it shows now. Whether it was elsewhere.
    pub fn come_back(&mut self) -> bool {
        let was_back = self.seen().is_some_and(Picture::is_back);
        if let Some(back) = &mut self.back {
            back.bottom();
        }
        self.drop_back();
        // What is on its way may come. It is no longer read in.
        if let Some(now) = &mut self.now {
            now.bottom();
        }
        was_back
    }
}

/// Why a view is over, when the server says no more.
const fn over(why: EndWhy) -> &'static str {
    match why {
        EndWhy::RunEnded => "It ended.",
        EndWhy::BlockGone => "It is gone.",
        EndWhy::CreatorAway => "What runs it is away.",
        EndWhy::HostUnreachable => "Its host can't be reached.",
        EndWhy::NotAllowed => "You may no longer see it.",
        _ => "It is no longer shown.",
    }
}
