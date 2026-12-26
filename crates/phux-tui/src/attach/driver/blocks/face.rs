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
use tokio::time::Instant;

use super::acts::Does;
use super::away::{Back, rejoin};
use super::bar::Bar;
use super::change::Dialog;
use super::copy::Copying;
use super::draw::Frame;
use super::keys::{Keys, Pointer};
use super::next::{Next, Signals, Typing, at};
use super::open::Opens;
use super::pane::Pane;
use super::person::Person;
use super::point::Drag;
use super::sessions::Sessions;
use super::{Left, Place, broken};
use crate::attach::driver::keyboard;
use crate::attach::driver::terminal::{RawModeGuard, install_panic_hook_once};
use crate::attach::driver::viewport::current_viewport;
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

/// Ask the terminal whether it tells keys apart as kitty does.
fn ask_kitty() -> io::Result<()> {
    let mut host = io::stdout();
    host.write_all(keyboard::ASK_KITTY)?;
    host.flush()?;
    note_asked();
    Ok(())
}

/// The session as this client shows it.
pub(super) struct Face {
    pub(super) link: Link,
    pub(super) place: Place,
    pub(super) sessions: Sessions,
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
    pub(super) due: Option<Instant>,
    drawn: Instant,
    /// Whether that frame may trust nothing on screen.
    whole: bool,
    /// Nobody types here, and nobody is to notice that it looks.
    pub(super) only_looks: bool,
}

impl Face {
    pub(super) fn new(
        link: Link,
        place: Place,
        mut person: Person,
        viewport: ViewportInfo,
    ) -> Self {
        let own = Own::new(Some(link.client()));
        Self {
            link,
            place,
            sessions: Sessions::default(),
            away: None,
            own,
            viewport,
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
            only_looks: false,
        }
    }

    /// Only look from now on, first at this block.
    pub(super) fn look_at(&mut self, block: Option<BlockKey>) {
        self.only_looks = true;
        if let (Some(view), Some(block)) = (self.link.mirror().view(), block) {
            self.own.focus(view, block);
        }
    }

    /// Whether every block on screen has something to show.
    pub(super) fn is_drawn(&self) -> bool {
        self.focus.is_some() && self.panes.values().all(Pane::is_drawn)
    }

    pub(super) async fn attach(mut self) -> Result<Left, AttachError> {
        // Before raw mode, so none is missed.
        let mut signals = Signals::listen()?;
        phux_crash::install_terminal_restore_only();
        install_panic_hook_once();
        let raw = RawModeGuard::install_with_stdout(&mut io::stdout(), self.person.pointer)?;
        let mut input = TtyInput::open();
        ask_kitty()?;
        let mut typing = Typing::new();
        let mut done = self.settled().await;
        let left = loop {
            if let Some(left) = self.over(done)? {
                break left;
            }
            if self.sessions.is_lost() {
                done = self.leave_out(&mut input, &mut typing).await;
                continue;
            }
            let (due, escape) = (self.due, typing.escape);
            let is_away = self.away.is_some();
            let late = self.opens.as_ref().map(|opens| opens.until);
            let popup = self.popup_due();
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
                way = self.sessions.next() => Next::Went(way),
                read = input.read(&mut typing.bytes) => match read? {
                    0 => Next::Told,
                    n => Next::Typed(n),
                },
                () = at(escape) => Next::Escape,
                () = at(due) => Next::Draw,
                () = at(late) => Next::Late,
                () = at(tick) => Next::Tick,
                () = at(popup) => Next::Popup,
                told = signals.next() => told,
            };
            done = self.goes_on(next, &mut typing).await;
        };
        self.leave().await;
        drop(raw);
        Ok(left)
    }

    /// Do what follows from what happened.
    async fn goes_on(&mut self, next: Next, typing: &mut Typing) -> Result<Option<Left>, Fault> {
        match next {
            Next::Told => return Ok(Some(Left::Told)),
            Next::Draw => self.draw()?,
            Next::Heard(message) => return self.heard(message).await,
            Next::Back(back) => return self.back(back).await,
            Next::Went(way) => return self.went(way).await,
            Next::Tick => self.tick(),
            Next::Popup => self.pop_up(),
            Next::Late => return self.late().await,
            Next::Resized => return self.resized().await,
            Next::Typed(n) => {
                let events = typing.parser.feed(&typing.bytes[..n]);
                crate::attach::cursor_shape::hear_cursor_shape(&mut typing.parser);
                let wait = typing.parser.flush_after();
                typing.escape = wait.map(|wait| Instant::now() + wait);
                return self.typed_now(events).await;
            }
            Next::Escape => {
                typing.escape = None;
                return self.typed(typing.parser.flush()).await;
            }
        }
        Ok(None)
    }

    /// Whether the attach is over after what was done. A server that is gone
    /// is waited for.
    fn over(&mut self, done: Result<Option<Left>, Fault>) -> Result<Option<Left>, AttachError> {
        match done {
            Ok(left) => Ok(left),
            Err(Fault::Link(why)) if why.is_lost() => {
                self.lose();
                Ok(None)
            }
            Err(Fault::Link(LinkError::Dismissed)) => Ok(Some(Left::Detached)),
            Err(Fault::Link(why)) => Err(broken(why)),
            Err(Fault::Host(why)) => Err(why),
        }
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

    async fn resized(&mut self) -> Result<Option<Left>, Fault> {
        self.measure()?;
        // At the same size too: that is how people and multiplexers have a
        // garbled screen drawn again.
        self.redraw_all();
        self.settled().await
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

    pub(super) fn tick(&mut self) {
        if let Some(bar) = &mut self.bar {
            bar.tick();
        }
        self.redraw();
    }

    async fn late(&mut self) -> Result<Option<Left>, Fault> {
        self.give_up();
        self.settled().await
    }

    pub(super) async fn settled(&mut self) -> Result<Option<Left>, Fault> {
        self.ask_to_copy();
        let is_over = !self.settle().await? && !self.sessions.is_going();
        Ok(is_over.then(|| self.end()))
    }

    /// Why there is nothing to draw any more.
    pub(super) const fn end(&self) -> Left {
        if self.link.mirror().is_gone() {
            Left::Ended
        } else {
            Left::Empty
        }
    }

    pub(super) async fn heard(
        &mut self,
        message: Result<ToClient, LinkError>,
    ) -> Result<Option<Left>, Fault> {
        let message = message?;
        // What is drawn of the rest says so itself. The bar shows the
        // records, and those change with this.
        if matches!(message, ToClient::EventSent(_) | ToClient::SessionViewed(_)) {
            self.redraw();
        }
        self.hear(message).await?;
        self.follow_commands();
        self.go_on().await
    }

    /// Go on with what was typed for what is here now.
    pub(super) async fn go_on(&mut self) -> Result<Option<Left>, Fault> {
        let mut held = self.landed();
        held.extend(self.sessions.held());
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
        if self.sessions.is_going() {
            self.stay("The server went away.".to_owned());
        }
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
            Back::NoSession => Ok(Some(Left::Ended)),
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
        if let Some(frame) = self.frame()? {
            let mut host = io::stdout().lock();
            host.write_all(&frame)?;
            host.flush()?;
        }
        Ok(())
    }

    /// What brings the screen up to date, if there is anything to draw.
    pub(super) fn frame(&mut self) -> Result<Option<Vec<u8>>, Fault> {
        self.due = None;
        self.drawn = Instant::now();
        let Some(focus) = self.focus else {
            return Ok(None);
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
        Ok(Some(out))
    }

    pub(super) async fn typed(&mut self, events: Vec<InputEvent>) -> Result<Option<Left>, Fault> {
        for event in events {
            if let InputEvent::Focus(focus) = &event {
                self.person.says.focus(*focus);
            }
            if let Some(opens) = &mut self.opens {
                opens.hold(event);
                continue;
            }
            let Some(event) = self.sessions.hold(event) else {
                continue;
            };
            if self.ends_popup(&event) {
                continue;
            }
            if self.copying.is_some() {
                self.heed(&event);
                self.copies(event).await?;
                continue;
            }
            if self.dialog.is_open() {
                let chosen = self.answer(event.clone()).await?;
                if let Some(does) = chosen
                    && let Some(left) = self.run(does, event).await?
                {
                    return Ok(Some(left));
                }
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
            if let Some(left) = self.run(does, event).await? {
                return Ok(Some(left));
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

    pub(super) async fn type_in(
        &mut self,
        focus: BlockKey,
        event: InputEvent,
    ) -> Result<(), Fault> {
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
