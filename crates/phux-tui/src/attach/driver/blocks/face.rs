//! One attach: what it waits for, what the person's keys and pointer do, and
//! when it draws.

use std::collections::BTreeMap;
use std::io::{self, Write as _};
use std::pin::Pin;
use std::time::Duration;

use phux_client::attach::input::make_named_key;
use phux_client::blocks::{Link, LinkError};
use phux_client_core::blocks::{Area, Own, Tiles};
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::{KeyAction, KeyEvent, ModSet, PhysicalKey};
use phux_protocol::input::mouse::{MouseAction, MouseEvent};
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::ViewportInfo;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;

use super::acts::{By, Does};
use super::away::{Back, rejoin};
use super::draw::Frame;
use super::keys::{self, Keys, Pointer};
use super::open::Opens;
use super::pane::Pane;
use super::person::Person;
use super::{Left, Place, broken};
use crate::attach::driver::keyboard;
use crate::attach::driver::terminal::{RawModeGuard, install_panic_hook_once};
use crate::attach::driver::viewport::{current_viewport, host_cell_px};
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
    pointer: Pointer,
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
            person,
            pointer: Pointer::default(),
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
                _ = winch.recv() => Next::Resized,
                _ = hup.recv() => Next::Told,
                _ = term.recv() => Next::Told,
            };
            done = match next {
                Next::Told => break Left::Told,
                Next::Draw => self.draw().map(|()| None),
                Next::Heard(message) => self.heard(message).await,
                Next::Back(back) => self.back(back).await,
                Next::Late => {
                    self.give_up();
                    self.settled().await
                }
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

    async fn settled(&mut self) -> Result<Option<Left>, Fault> {
        Ok((!self.settle().await?).then_some(Left::Empty))
    }

    async fn heard(&mut self, message: Result<ToClient, LinkError>) -> Result<Option<Left>, Fault> {
        self.hear(message?).await?;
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

    pub(super) fn host(&self) -> Area {
        Area {
            x: 0,
            y: 0,
            width: self.viewport.cols.max(1).into(),
            height: self.viewport.rows.max(1).into(),
        }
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
        let mode = self.person.keys.mode();
        let mode = || mode.map(|mode| format!("Keys are for {mode}. Escape ends that."));
        self.said.clone().or_else(mode)
    }

    fn draw(&mut self) -> Result<(), Fault> {
        self.due = None;
        self.drawn = Instant::now();
        let Some(focus) = self.focus else {
            return Ok(());
        };
        let news = self.news();
        let mut out = Vec::new();
        let frame = Frame {
            host: self.host(),
            tiles: &self.tiles,
            panes: &mut self.panes,
            focus,
            whole: self.whole,
            news: news.as_deref(),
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
            if let Some(opens) = &mut self.opens {
                opens.hold(event);
                continue;
            }
            let does = match &event {
                InputEvent::Key(key) => self.pressed(key),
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
                (Does::Scroll(by), Some(focus)) => self.scroll(focus, by).await?,
                (Does::Return, Some(focus)) => self.come_back(focus),
                (Does::Split(side), Some(_)) => self.split(side).await?,
                (Does::NewTab, Some(_)) => self.new_tab().await?,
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

    /// What a key does. It also ends what the person was told.
    fn pressed(&mut self, key: &KeyEvent) -> Does {
        let mode = |keys: &Keys| keys.mode().map(str::to_owned);
        let had = mode(&self.person.keys);
        let does = self.person.keys.key(key);
        let was_told = key.action == KeyAction::Press && self.said.take().is_some();
        if was_told || mode(&self.person.keys) != had {
            self.redraw_all();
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

    async fn pointed(&mut self, event: MouseEvent) -> Result<(), Fault> {
        let cell = host_cell_px(&self.viewport);
        let extent = |block: BlockKey| Some(self.panes.get(&block)?.seen()?.extent());
        let to = self.pointer.event(event, &self.tiles, extent, cell);
        let Some((block, routed)) = to else {
            return Ok(());
        };
        if let Some(lines) = keys::wheel(&event) {
            return self.wheel(block, lines, routed).await;
        }
        let presses = event.action == MouseAction::Press && keys::is_button(&event);
        if presses && self.focus != Some(block) {
            if let Some(view) = self.link.mirror().view() {
                self.own.focus(view, block);
            }
            self.settle().await?;
        }
        self.put(block, routed).await
    }

    /// The wheel is the program's if it asked for the pointer. One that has
    /// the screen to itself may want arrow keys. Else it moves through what
    /// the block showed before.
    async fn wheel(
        &mut self,
        block: BlockKey,
        lines: isize,
        routed: InputEvent,
    ) -> Result<(), Fault> {
        let Some(seen) = self.panes.get(&block).and_then(Pane::seen) else {
            return Ok(());
        };
        if !seen.is_back() {
            if seen.takes_pointer() {
                return self.put(block, routed).await;
            }
            if seen.wheel_is_arrows() {
                let up = lines < 0;
                let arrow = if up {
                    PhysicalKey::ArrowUp
                } else {
                    PhysicalKey::ArrowDown
                };
                for _ in 0..lines.unsigned_abs() {
                    let key = make_named_key(arrow, ModSet::empty());
                    self.put(block, InputEvent::Key(key)).await?;
                }
                return Ok(());
            }
        }
        self.scroll(block, By::Lines(lines)).await
    }
}
