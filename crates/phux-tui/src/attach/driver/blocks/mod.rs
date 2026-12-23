//! The unfinished 2.0 terminal UI: one session of a 2.0 server on this
//! machine, drawn in the host's terminal.
//!
//! It attaches, draws the tab's blocks, types, resizes and detaches. The
//! records are [`phux_client::blocks::Link`]'s, what is on screen is
//! [`phux_client_core::blocks::Own`]'s, and every view is an ordinary
//! terminal drawn by the 1.x renderer. There is no bar, no menu and no
//! config yet, and popups are not drawn.

mod draw;
mod keys;
mod pane;

use std::collections::BTreeMap;
use std::io::{self, IsTerminal as _, Write as _};
use std::path::Path;
use std::time::Duration;

use phux_client::blocks::{Link, LinkError};
use phux_client_core::blocks::{Area, Measure, OpenTab, Opening, Own, Request, Tiles};
use phux_core::block::{BlockKey, FlavorRef, Opaque, RunState};
use phux_core::{Attrs, SessionLifetime};
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::input::mouse::MouseAction;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{EndWhy, ToClient};
use phux_protocol::v2::terminal::{CREATOR, OPTIONS, SHELL, act_of, event_bytes};
use phux_protocol::wire::frame::ViewportInfo;
use tokio::signal::unix::{SignalKind, signal};
use tokio::time::Instant;

use self::keys::{Does, Keys, Pointer};
use self::pane::{Pane, View};
use super::terminal::{RawModeGuard, install_panic_hook_once};
use super::viewport::{current_viewport, host_cell_px, resize_cell_px};
use crate::attach::outcome::AttachError;
use crate::attach::tty_input::TtyInput;

/// The least time between two frames.
const FRAME: Duration = Duration::from_millis(8);

/// How long the server has to say goodbye.
const GOODBYE: Duration = Duration::from_secs(1);

/// How an attach came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Left {
    /// The person detached.
    Detached,
    /// The session has nothing left to show.
    Empty,
    /// The host's terminal is gone, or this process was told to end.
    Told,
}

fn broken(why: LinkError) -> AttachError {
    match why {
        LinkError::Io(why) => AttachError::Io(why),
        LinkError::Refused(why) => AttachError::Refused(why),
        other => AttachError::Protocol(other.to_string()),
    }
}

/// A tab with the person's shell.
fn shell() -> Result<OpenTab, AttachError> {
    let name = |why| AttachError::Protocol(format!("{why}"));
    let flavor = FlavorRef {
        creator: CREATOR.parse().map_err(name)?,
        flavor: SHELL.parse().map_err(name)?,
        from: None,
        base: None,
    };
    let options = Opaque {
        format: OPTIONS.into(),
        bytes: Vec::new().into(),
    };
    Ok(OpenTab::of(Opening::new(flavor, options)))
}

/// Attach to the session with this name, and make it, with a shell, if there
/// is none.
///
/// # Errors
///
/// [`AttachError`]. The host's terminal is as it was before then too.
pub async fn run(socket: &Path, session: &str) -> Result<Left, AttachError> {
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        return Err(AttachError::NotATty);
    }
    let mut link = Link::connect(socket, "phux").await.map_err(broken)?;
    let tab = shell()?;
    let ensure = Request::ensure_session(
        session.to_owned(),
        SessionLifetime::Persistent,
        Attrs::default(),
        std::slice::from_ref(&tab),
    );
    let done = link.done(&ensure).await.map_err(broken)?;
    let Some(key) = done.session else {
        return Err(AttachError::Protocol("no session was made".to_owned()));
    };
    let key = phux_core::SessionKey::from_bytes(*key.as_bytes());
    link.watch(key).await.map_err(broken)?;
    let is_empty = |link: &Link| {
        let view = link.mirror().view();
        view.is_none_or(|view| view.tabs().next().is_none())
    };
    if is_empty(&link) {
        let open = Request::open_tab(key, None, &tab);
        link.done(&open).await.map_err(broken)?;
        while is_empty(&link) {
            link.next().await.map_err(broken)?;
        }
    }
    Face::new(link)?.attach().await
}

/// What happened next.
enum Next {
    Heard(Box<ToClient>),
    Typed(usize),
    Escape,
    Resized,
    Told,
    Draw,
}

/// The session as this client shows it.
struct Face {
    link: Link,
    own: Own,
    viewport: ViewportInfo,
    tiles: Tiles,
    focus: Option<BlockKey>,
    panes: BTreeMap<BlockKey, Pane>,
    keys: Keys,
    pointer: Pointer,
    pictures: u128,
    /// When the next frame may be drawn, if one is due.
    due: Option<Instant>,
    drawn: Instant,
    /// Whether that frame may trust what is on screen.
    whole: bool,
}

impl Face {
    fn new(link: Link) -> Result<Self, AttachError> {
        let own = Own::new(Some(link.client()));
        Ok(Self {
            link,
            own,
            viewport: current_viewport()?,
            tiles: Tiles {
                spots: Vec::new(),
                dividers: Vec::new(),
            },
            focus: None,
            panes: BTreeMap::new(),
            keys: Keys::default(),
            pointer: Pointer::default(),
            pictures: 0,
            due: None,
            drawn: Instant::now(),
            whole: true,
        })
    }

    async fn attach(mut self) -> Result<Left, AttachError> {
        // Before raw mode, so none is missed.
        let mut winch = signal(SignalKind::window_change())?;
        let mut hup = signal(SignalKind::hangup())?;
        let mut term = signal(SignalKind::terminate())?;
        phux_crash::install_terminal_restore_only();
        install_panic_hook_once();
        let raw = RawModeGuard::install_with_stdout(&mut io::stdout(), true)?;
        let mut input = TtyInput::open();
        let mut parser = super::keyboard::parser();
        let mut typed = [0; 8192];
        let mut escape: Option<Instant> = None;
        let left = loop {
            if !self.settle().await? {
                break Left::Empty;
            }
            let due = self.due;
            let next = tokio::select! {
                heard = self.link.next() => Next::Heard(Box::new(heard.map_err(broken)?)),
                read = input.read(&mut typed) => match read? {
                    0 => Next::Told,
                    n => Next::Typed(n),
                },
                () = tokio::time::sleep_until(escape.unwrap_or_else(Instant::now)), if escape.is_some() => Next::Escape,
                () = tokio::time::sleep_until(due.unwrap_or_else(Instant::now)), if due.is_some() => Next::Draw,
                _ = winch.recv() => Next::Resized,
                _ = hup.recv() => Next::Told,
                _ = term.recv() => Next::Told,
            };
            let events = match next {
                Next::Heard(message) => {
                    self.hear(*message).await?;
                    continue;
                }
                Next::Typed(n) => {
                    // The terminal had its new size before these keys. The
                    // signal that says so may come after them.
                    if self.measure()? && !self.settle().await? {
                        break Left::Empty;
                    }
                    let events = parser.feed(&typed[..n]);
                    crate::attach::cursor_shape::hear_cursor_shape(&mut parser);
                    escape = parser.flush_after().map(|wait| Instant::now() + wait);
                    events
                }
                Next::Escape => {
                    escape = None;
                    parser.flush()
                }
                Next::Resized => {
                    self.measure()?;
                    continue;
                }
                Next::Draw => {
                    self.draw()?;
                    continue;
                }
                Next::Told => break Left::Told,
            };
            if self.typed(events).await? {
                break Left::Detached;
            }
        };
        self.leave().await;
        drop(raw);
        Ok(left)
    }

    /// Take the size of the person's terminal. Whether it is another now.
    fn measure(&mut self) -> Result<bool, AttachError> {
        let had = std::mem::replace(&mut self.viewport, current_viewport()?);
        let is_new = self.viewport != had;
        if is_new {
            self.whole = true;
            self.redraw();
        }
        Ok(is_new)
    }

    /// Say goodbye. The session goes on whether or not the server hears it.
    async fn leave(&mut self) {
        let goodbye = async {
            self.link.send(ask::Detach {}).await?;
            loop {
                self.link.next().await?;
            }
        };
        let ended: Result<Result<(), LinkError>, _> = tokio::time::timeout(GOODBYE, goodbye).await;
        drop(ended);
    }

    fn redraw(&mut self) {
        self.due.get_or_insert(self.drawn + FRAME);
    }

    fn draw(&mut self) -> Result<(), AttachError> {
        self.due = None;
        self.drawn = Instant::now();
        let Some(focus) = self.focus else {
            return Ok(());
        };
        let mut out = Vec::new();
        draw::frame(&mut out, &self.tiles, &mut self.panes, focus, self.whole)?;
        self.whole = false;
        let mut host = io::stdout().lock();
        host.write_all(&out)?;
        host.flush()?;
        Ok(())
    }

    /// Fit everything to the session as it is now: which blocks are drawn
    /// and where, and a view of each. `false`: there is nothing to draw.
    async fn settle(&mut self) -> Result<bool, AttachError> {
        let Some(view) = self.link.mirror().view() else {
            return Ok(true); // It is being read again.
        };
        self.own.settle(view);
        let Some(screen) = self.own.screen(view) else {
            return Ok(false);
        };
        let area = Area {
            x: 0,
            y: 0,
            width: self.viewport.cols.max(1).into(),
            height: self.viewport.rows.max(1).into(),
        };
        let tiles = screen.tile(area, Measure::CELLS);
        let mut wanted = Vec::new();
        for tile in &tiles.spots {
            let block = view.block(tile.spot.drawn);
            let run = block.and_then(|block| block.run.as_ref());
            // A block that is about to start has nothing to look at.
            let starts = run.is_none_or(|run| run.state == RunState::Starting);
            wanted.push((tile.spot.drawn, tile.area, (run.map(|run| run.id), starts)));
        }
        if self.focus != Some(screen.focus) {
            self.focus = Some(screen.focus);
            self.redraw();
        }
        if self.tiles != tiles {
            self.tiles = tiles;
            self.whole = true;
            self.redraw();
        }
        let gone: Vec<_> = self
            .panes
            .extract_if(.., |block, _| {
                !wanted.iter().any(|(drawn, ..)| drawn == block)
            })
            .collect();
        for (_, pane) in gone {
            // One that is only asked for is closed when it opens.
            if let View::Open { stream, .. } = pane.view {
                self.close(stream).await?;
            }
        }
        let cell = resize_cell_px(&self.viewport);
        for (block, area, of) in wanted {
            let size = pane::cells(draw::place(area).1, cell);
            self.fit(block, size, of).await?;
        }
        Ok(true)
    }

    /// See that a block has a view, of this size.
    async fn fit(
        &mut self,
        block: BlockKey,
        size: phux_protocol::v2::Size,
        of: (Option<phux_core::block::RunId>, bool),
    ) -> Result<(), AttachError> {
        if let Some(pane) = self.panes.get_mut(&block)
            && (pane.view != View::Over || pane.of == of)
        {
            // A view that is only asked for gets it when it opens.
            if pane.size != size
                && let View::Open { stream, .. } = pane.view
            {
                pane.size = size.clone();
                let resize = ask::Resize { stream, size };
                self.link.send(resize).await.map_err(broken)?;
            }
            return Ok(());
        }
        let request = self.link.number();
        let name = self.link.block(block).map_err(broken)?;
        self.panes
            .insert(block, Pane::new(request, of, size.clone())?);
        let open = pane::open(request, name, size);
        self.link.send(open).await.map_err(broken)
    }

    async fn close(&mut self, stream: StreamId) -> Result<(), AttachError> {
        let close = ask::ViewClose { stream };
        self.link.send(close).await.map_err(broken)
    }

    fn asked(&self, request: u32) -> Option<BlockKey> {
        let mut panes = self.panes.iter();
        let found = panes.find(|(_, pane)| pane.view == View::Asked(request));
        found.map(|(block, _)| *block)
    }

    fn of_stream(&mut self, on: StreamId) -> Option<&mut Pane> {
        self.panes
            .values_mut()
            .find(|pane| matches!(pane.view, View::Open { stream, .. } if stream == on))
    }

    async fn hear(&mut self, message: ToClient) -> Result<(), AttachError> {
        match message {
            ToClient::ViewOpened(answer) => {
                let Some(block) = self.asked(answer.request_id) else {
                    return self.close(answer.stream).await;
                };
                let Some(pane) = self.panes.get_mut(&block) else {
                    return Ok(());
                };
                pane.opened(&answer);
                let waiting = std::mem::take(&mut pane.waiting);
                // The size may have changed since it was asked for, and
                // what waits was typed after that.
                self.settle().await?;
                for event in waiting {
                    self.put(block, event).await?;
                }
            }
            ToClient::Failed(failed) => {
                let block = failed.request_id.and_then(|id| self.asked(id));
                if let Some(pane) = block.and_then(|block| self.panes.get_mut(&block)) {
                    pane.over(failed.message);
                    self.redraw();
                }
            }
            ToClient::CutBegin(cut) => {
                self.pictures += 1;
                let number = self.pictures;
                if let Some(pane) = self.of_stream(cut.stream) {
                    pane.begin(&cut, number)?;
                }
            }
            ToClient::CutChunk(part) => {
                if let Some(pane) = self.of_stream(part.stream) {
                    pane.part(&part.bytes.0);
                }
            }
            ToClient::CutReady(cut) => {
                if let Some(pane) = self.of_stream(cut.stream) {
                    pane.ready();
                    self.redraw();
                }
            }
            ToClient::Output(output) => {
                if let Some(pane) = self.of_stream(output.stream) {
                    pane.output(&output.bytes.0);
                    self.redraw();
                }
            }
            ToClient::ViewEnd(end) => {
                if let Some(pane) = self.of_stream(end.stream) {
                    pane.over(end.message.unwrap_or_else(|| over(end.why).to_owned()));
                    self.redraw();
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// Whether the person detached.
    async fn typed(&mut self, events: Vec<InputEvent>) -> Result<bool, AttachError> {
        for event in events {
            let does = match &event {
                InputEvent::Key(key) => self.keys.key(key),
                InputEvent::Mouse(mouse) => {
                    self.pointed(*mouse).await?;
                    continue;
                }
                _ => Does::Type,
            };
            match does {
                Does::Nothing => {}
                Does::Detach => return Ok(true),
                Does::Type => {
                    if let Some(focus) = self.focus {
                        self.put(focus, event).await?;
                    }
                }
                does => {
                    self.look(does);
                    if !self.settle().await? {
                        return Ok(false);
                    }
                }
            }
        }
        Ok(false)
    }

    /// Show another tab, or give another block the keyboard.
    fn look(&mut self, does: Does) {
        let Some(view) = self.link.mirror().view() else {
            return;
        };
        match does {
            Does::Look(side) => {
                if let Some(block) = self.own.look(view, side) {
                    self.own.focus(view, block);
                }
            }
            Does::Tab(by) => {
                let tabs: Vec<_> = view.tabs().map(|tab| tab.key).collect();
                let shown = self.own.screen(view).and_then(|screen| screen.tab);
                let at = tabs.iter().position(|tab| Some(*tab) == shown);
                let Some(at) = at else { return };
                let to = at.wrapping_add_signed(by).wrapping_add(tabs.len()) % tabs.len();
                self.own.show_tab(view, tabs[to]);
            }
            Does::Type | Does::Nothing | Does::Detach => {}
        }
    }

    async fn pointed(
        &mut self,
        event: phux_protocol::input::mouse::MouseEvent,
    ) -> Result<(), AttachError> {
        let cell = host_cell_px(&self.viewport);
        let extent = |block: BlockKey| self.panes.get(&block)?.extent();
        let to = self.pointer.event(event, &self.tiles, extent, cell);
        let Some((block, routed)) = to else {
            return Ok(());
        };
        let presses = event.action == MouseAction::Press && keys::is_button(&event);
        if presses && self.focus != Some(block) {
            if let Some(view) = self.link.mirror().view() {
                self.own.focus(view, block);
            }
            self.settle().await?;
        }
        self.put(block, routed).await
    }

    /// Give a block input, or keep it for when its view is open.
    async fn put(&mut self, block: BlockKey, event: InputEvent) -> Result<(), AttachError> {
        let Some(pane) = self.panes.get_mut(&block) else {
            return Ok(());
        };
        match pane.view {
            View::Asked(_) => pane.wait(event),
            View::Open {
                stream,
                events: Some(format),
            } => {
                let bytes = event_bytes(&event);
                let put = self.link.input(stream, act_of(&event), format, bytes);
                put.await.map_err(broken)?;
            }
            View::Open { events: None, .. } | View::Over => {}
        }
        Ok(())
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
