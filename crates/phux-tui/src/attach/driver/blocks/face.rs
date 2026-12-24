//! One attach: what it waits for, what the person's keys and pointer do, and
//! when it draws.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::pin::Pin;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_client_core::blocks::{Area, Own, Tiles};
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, PhysicalKey};
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::ViewportInfo;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;

use super::acts::{Called, Does};
use super::away::{Back, rejoin};
use super::bar::Bar;
use super::change::Dialog;
use super::copy::Copying;
use super::draw::Frame;
use super::keys::{Keys, Pointer};
use super::open::Opens;
use super::pane::Pane;
use super::person::Person;
use super::point::Drag;
use super::{Left, Place, broken};
use crate::attach::driver::keyboard;
use crate::attach::driver::terminal::{RawModeGuard, install_panic_hook_once};
use crate::attach::driver::viewport::current_viewport;
use crate::attach::input_dispatch::args::scroll_lines;
use crate::attach::outcome::AttachError;
use crate::attach::terminal_probe::note_asked;
use crate::attach::tty_input::TtyInput;

/// The least time between two frames.
const FRAME: Duration = Duration::from_millis(8);
/// How long the server has to say goodbye.
const GOODBYE: Duration = Duration::from_secs(1);

/// What went wrong: with the server, or with the host's terminal.
pub(super) enum Fault {
    Link(LinkError),
    Host(AttachError),
}

impl From<LinkError> for Fault {
    fn from(why: LinkError) -> Self {
        Self::Link(why)
    }
}

impl From<AttachError> for Fault {
    fn from(why: AttachError) -> Self {
        Self::Host(why)
    }
}

impl From<io::Error> for Fault {
    fn from(why: io::Error) -> Self {
        Self::Host(why.into())
    }
}

/// What happened next.
enum Next {
    Heard(Result<ToClient, LinkError>),
    Typed(usize),
    Escape,
    Resized,
    Told,
    Draw,
    Back(Back),
    /// A new block was waited for long enough.
    Late,
    /// The bar is to be looked at.
    Tick,
}

/// The session as this client shows it.
pub(super) struct Face {
    pub(super) link: Link,
    place: Place,
    /// The server is away, and this is what waits for it. Until then `link`
    /// is only good for its records.
    pub(super) away: Option<Pin<Box<dyn Future<Output = Back>>>>,
    pub(super) own: Own,
    pub(super) viewport: ViewportInfo,
    pub(super) tiles: Tiles,
    pub(super) focus: Option<BlockKey>,
    pub(super) panes: BTreeMap<BlockKey, Pane>,
    pub(super) person: Person,
    pub(super) pointer: Pointer,
    pub(super) bar: Option<Bar>,
    /// The divider the pointer holds.
    pub(super) drag: Option<Drag>,
    /// What the person is asked.
    pub(super) dialog: Dialog,
    /// The pane they copy from. The dialog is its selection then.
    pub(super) copying: Option<Copying>,
    /// What the person changed and is not answered yet.
    pub(super) asked: Vec<u32>,
    /// What was asked for and is not here yet.
    pub(super) opens: Option<Opens>,
    /// What the person is told, until they press a key.
    said: Option<String>,
    /// Counts starting pictures.
    pub(super) pictures: u128,
    /// When the next frame may be drawn, if one is due.
    due: Option<Instant>,
    drawn: Instant,
    /// Whether that frame may trust nothing on screen.
    whole: bool,
}

impl Face {
    pub(super) fn new(link: Link, place: Place, mut person: Person) -> Result<Self, AttachError> {
        let own = Own::new(Some(link.client()));
        Ok(Self {
            link,
            place,
            away: None,
            own,
            viewport: current_viewport()?,
            tiles: Tiles {
                spots: Vec::new(),
                dividers: Vec::new(),
            },
            focus: None,
            panes: BTreeMap::new(),
            said: person.trouble.take(),
            bar: person.bar.take().map(Bar::new),
            person,
            pointer: Pointer::default(),
            drag: None,
            dialog: Dialog::default(),
            copying: None,
            asked: Vec::new(),
            opens: None,
            pictures: 0,
            due: None,
            drawn: Instant::now(),
            whole: true,
        })
    }

    pub(super) async fn attach(mut self) -> Result<Left, AttachError> {
        // Before raw mode, so none is missed.
        let mut winch = signal(SignalKind::window_change())?;
        let mut hup = signal(SignalKind::hangup())?;
        let mut term = signal(SignalKind::terminate())?;
        phux_crash::install_terminal_restore_only();
        install_panic_hook_once();
        let raw = RawModeGuard::install_with_stdout(&mut io::stdout(), self.person.pointer)?;
        let mut input = TtyInput::open();
        let mut host = io::stdout();
        host.write_all(keyboard::ASK_KITTY)?;
        host.flush()?;
        note_asked();
        let mut parser = keyboard::parser().asked_kitty();
        let mut typed = [0; 8192];
        let mut escape: Option<Instant> = None;
        let mut done = self.settled().await;
        let left = loop {
            match done {
                Ok(None) => {}
                Ok(Some(left)) => break left,
                Err(Fault::Link(why)) if why.is_lost() => self.lose(),
                Err(Fault::Link(why)) => return Err(broken(why)),
                Err(Fault::Host(why)) => return Err(why),
            }
            let due = self.due;
            let is_away = self.away.is_some();
            let late = self.opens.as_ref().map(|opens| opens.until);
            let tick = self.bar.as_ref().map(|bar| bar.next);
            let back = async {
                match &mut self.away {
                    Some(back) => back.await,
                    None => std::future::pending().await,
                }
            };
            let next = tokio::select! {
                heard = self.link.next(), if !is_away => Next::Heard(heard),
                back = back => Next::Back(back),
                read = input.read(&mut typed) => match read? {
                    0 => Next::Told,
                    n => Next::Typed(n),
                },
                () = tokio::time::sleep_until(escape.unwrap_or_else(Instant::now)), if escape.is_some() => Next::Escape,
                () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => Next::Draw,
                () = tokio::time::sleep_until(late.unwrap_or_else(Instant::now)), if late.is_some() => Next::Late,
                () = tokio::time::sleep_until(tick.unwrap_or_else(Instant::now)), if tick.is_some() => Next::Tick,
                _ = winch.recv() => Next::Resized,
                _ = hup.recv() => Next::Told,
                _ = term.recv() => Next::Told,
            };
            done = match next {
                Next::Told => break Left::Told,
                Next::Draw => self.draw().map(|()| None),
                Next::Heard(message) => self.heard(message).await,
                Next::Back(back) => self.back(back).await,
                Next::Tick => {
                    self.tick();
                    Ok(None)
                }
                Next::Late => self.late().await,
                Next::Resized => {
                    self.measure()?;
                    // At the same size too: that is how people and
                    // multiplexers have a garbled screen drawn again.
                    self.redraw_all();
                    self.settled().await
                }
                Next::Typed(n) => {
                    let events = parser.feed(&typed[..n]);
                    crate::attach::cursor_shape::hear_cursor_shape(&mut parser);
                    escape = parser.flush_after().map(|wait| Instant::now() + wait);
                    self.typed_now(events).await
                }
                Next::Escape => {
                    escape = None;
                    self.typed(parser.flush()).await
                }
            };
        };
        self.leave().await;
        drop(raw);
        Ok(left)
    }

    /// Say goodbye. The session goes on whether or not the server hears it.
    async fn leave(&mut self) {
        if self.away.is_some() {
            return;
        }
        let goodbye = async {
            self.link.send(ask::Detach {}).await?;
            loop {
                self.link.next().await?;
            }
        };
        let ended: Result<Result<(), LinkError>, _> = tokio::time::timeout(GOODBYE, goodbye).await;
        drop(ended);
    }

    /// Take the size of the person's terminal. Whether it is another now.
    fn measure(&mut self) -> Result<bool, AttachError> {
        let had = std::mem::replace(&mut self.viewport, current_viewport()?);
        let is_new = self.viewport != had;
        if is_new {
            self.redraw_all();
        }
        Ok(is_new)
    }

    /// The terminal had its new size before these keys. The signal that says
    /// so may come after them.
    async fn typed_now(&mut self, events: Vec<InputEvent>) -> Result<Option<Left>, Fault> {
        if self.measure()?
            && let Some(left) = self.settled().await?
        {
            return Ok(Some(left));
        }
        self.typed(events).await
    }

    fn tick(&mut self) {
        if let Some(bar) = &mut self.bar {
            bar.tick();
        }
        self.redraw();
    }

    async fn late(&mut self) -> Result<Option<Left>, Fault> {
        self.give_up();
        self.settled().await
    }

    async fn settled(&mut self) -> Result<Option<Left>, Fault> {
        Ok((!self.settle().await?).then_some(Left::Empty))
    }

    async fn heard(&mut self, message: Result<ToClient, LinkError>) -> Result<Option<Left>, Fault> {
        let message = message?;
        // What is drawn of the rest says so itself. The bar shows the
        // records, and those change with this.
        if matches!(message, ToClient::EventSent(_) | ToClient::SessionViewed(_)) {
            self.redraw();
        }
        self.hear(message).await?;
        let held = self.landed();
        if held.is_empty() {
            return self.settled().await;
        }
        // Only what is settled can be typed into.
        match self.settled().await? {
            None => self.typed(held).await,
            left => Ok(left),
        }
    }

    /// The server is gone. What is on screen stays, and the keys still work.
    fn lose(&mut self) {
        if self.away.is_some() {
            return;
        }
        for pane in self.panes.values_mut() {
            pane.unlink();
        }
        self.opens = None;
        self.asked.clear();
        let Place {
            socket,
            session,
            patience,
        } = self.place.clone();
        self.away = Some(Box::pin(rejoin(socket, session, patience)));
        self.redraw_all();
    }

    async fn back(&mut self, back: Back) -> Result<Option<Left>, Fault> {
        self.away = None;
        match back {
            Back::Here(link) => {
                self.link = *link;
                self.own.set_client(Some(self.link.client()));
                self.redraw_all();
                self.settled().await
            }
            Back::NoSession => Ok(Some(Left::Empty)),
            Back::Gone => Ok(Some(Left::Away)),
            Back::Not(why) => Err(Fault::Host(broken(why))),
        }
    }

    /// Where the blocks go: everywhere but on the bar's row.
    pub(super) fn host(&self) -> Area {
        let row = self.bar_row();
        Area {
            x: 0,
            y: u32::from(row == Some(0)),
            width: self.viewport.cols.max(1).into(),
            height: u32::from(self.viewport.rows.max(1)) - u32::from(row.is_some()),
        }
    }

    /// The bar's row. It has none where nothing else would fit.
    pub(super) fn bar_row(&self) -> Option<u16> {
        let last = self.viewport.rows.checked_sub(1).filter(|last| *last > 0)?;
        let on_top = self.bar.as_ref()?.is_on_top();
        Some(if on_top { 0 } else { last })
    }

    pub(super) fn redraw(&mut self) {
        self.due.get_or_insert(self.drawn + FRAME);
    }

    pub(super) fn redraw_all(&mut self) {
        self.whole = true;
        self.redraw();
    }

    /// Tell the person something, until they press a key.
    pub(super) fn say(&mut self, what: String) {
        self.said = Some(what);
        self.redraw_all();
    }

    /// What there is to tell now.
    fn news(&self) -> Option<String> {
        if self.away.is_some() {
            let leave = self.person.keys.leave.as_ref();
            let leave = leave.map_or_else(String::new, |keys| format!(" {keys} leaves."));
            return Some(format!(
                "The server went away. Waiting for it to come back.{leave}"
            ));
        }
        // The bar says it where there is one.
        let mode = self.person.keys.mode().filter(|_| self.bar_row().is_none());
        let mode = || mode.map(|mode| format!("Keys are for {mode}. Escape ends that."));
        self.said.clone().or_else(mode)
    }

    fn draw(&mut self) -> Result<(), Fault> {
        self.due = None;
        self.drawn = Instant::now();
        let Some(focus) = self.focus else {
            return Ok(());
        };
        self.follow_copy();
        self.feed_bar();
        let news = self.news();
        let host = self.host();
        let size = (self.viewport.cols, self.viewport.rows);
        let has_bar = self.bar_row().is_some();
        let view = self.link.mirror().view();
        let session = view.map_or("", |view| &view.session().name);
        let mut out = Vec::new();
        let frame = Frame {
            host,
            bar: self
                .bar
                .as_mut()
                .filter(|_| has_bar)
                .map(|bar| (bar, size, session)),
            tiles: &self.tiles,
            panes: &mut self.panes,
            focus,
            whole: self.whole,
            news: news.as_deref(),
            dialog: &self.dialog.overlays,
            copies: self.copying.as_ref().map(|copying| copying.block),
            looks: self.copying.as_ref().is_some_and(Copying::is_looking),
            theme: &self.person.theme,
        };
        frame.write(&mut out)?;
        self.whole = false;
        let mut host = io::stdout().lock();
        host.write_all(&out)?;
        host.flush()?;
        Ok(())
    }

    async fn typed(&mut self, events: Vec<InputEvent>) -> Result<Option<Left>, Fault> {
        for event in events {
            if let InputEvent::Focus(focus) = &event {
                self.person.says.focus(*focus);
            }
            if let Some(opens) = &mut self.opens {
                opens.hold(event);
                continue;
            }
            if self.copying.is_some() {
                self.heed(&event);
                self.copies(event).await?;
                continue;
            }
            if self.dialog.is_open() {
                self.answer(event).await?;
                continue;
            }
            let does = match &event {
                InputEvent::Key(key) => self.pressed(key),
                InputEvent::Mouse(mouse) if self.is_on_bar(mouse) => self.pointed_at_bar(mouse),
                InputEvent::Mouse(mouse) => {
                    self.pointed(*mouse).await?;
                    continue;
                }
                _ => Does::Type,
            };
            match (does, self.focus) {
                (Does::Nothing, _) | (_, None) => {}
                (Does::Detach, _) if self.away.is_some() => return Ok(Some(Left::Away)),
                (Does::Detach, _) => return Ok(Some(Left::Detached)),
                (Does::Type, Some(focus)) => self.type_in(focus, event).await?,
                (Does::Scroll(how), Some(focus)) => {
                    let seen = self.panes.get(&focus).and_then(Pane::seen);
                    let rows = seen.map_or(1, |seen| seen.extent().1);
                    self.scroll(focus, scroll_lines(&how, rows)).await?;
                }
                (Does::Copy, Some(focus)) => self.copy_with_keys(focus),
                (Does::Split(side), Some(_)) => self.split(side).await?,
                (Does::NewTab, Some(_)) => self.new_tab().await?,
                (Does::Resize(side, cells), Some(_)) => {
                    self.resize(side, cells).await?;
                    self.settle().await?;
                }
                (Does::MoveTab(to), Some(_)) => self.move_tab(to).await?,
                (Does::Close(what), Some(_)) => self.ask_to_close(what),
                (Does::Rename(Called::Tab, name), Some(_)) => self.rename_tab(name).await?,
                (Does::Rename(Called::Session, name), Some(_)) => self.rename_session(name).await?,
                (Does::NotYet(what), Some(_)) => {
                    self.say(format!("This terminal UI has no {what} yet."));
                }
                (Does::Look(to), Some(_)) => {
                    self.look(to);
                    if !self.settle().await? {
                        return Ok(Some(Left::Empty));
                    }
                }
            }
        }
        self.settled().await
    }

    /// A key ends what the person was told.
    fn heed(&mut self, event: &InputEvent) {
        let presses = matches!(event, InputEvent::Key(key) if key.action == KeyAction::Press);
        if presses && self.said.take().is_some() {
            self.redraw_all();
        }
    }

    /// What a key does. It also ends what the person was told.
    fn pressed(&mut self, key: &KeyEvent) -> Does {
        let mode = |keys: &Keys| keys.mode().map(str::to_owned);
        let had = mode(&self.person.keys);
        let waited = self.person.keys.is_pending();
        let does = self.person.keys.key(key);
        let was_told = key.action == KeyAction::Press && self.said.take().is_some();
        if was_told || mode(&self.person.keys) != had {
            self.redraw_all();
        }
        if self.person.keys.is_pending() != waited {
            self.redraw();
        }
        does
    }

    async fn type_in(&mut self, focus: BlockKey, event: InputEvent) -> Result<(), Fault> {
        if let InputEvent::Key(key) = &event
            && key.key == PhysicalKey::Enter
            && key.action == KeyAction::Press
            && self.enter(focus).await?
        {
            return Ok(());
        }
        // Whoever types wants to see it.
        if matches!(event, InputEvent::Key(_) | InputEvent::Paste(_)) {
            self.come_back(focus);
        }
        self.put(focus, event).await
    }

    fn come_back(&mut self, block: BlockKey) {
        let pane = self.panes.get_mut(&block);
        if pane.is_some_and(Pane::come_back) {
            self.redraw();
        }
    }
}
