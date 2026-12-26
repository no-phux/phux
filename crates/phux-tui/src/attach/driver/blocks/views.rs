//! The view of every block that is drawn, and what goes in and out of them.

use phux_client_core::blocks::Measure;
use phux_client_core::shown::{Fit, Heard, Of, Put, Typed};
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::v2::Size;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{Failed, ToClient};

use super::face::{Face, Fault};
use super::pane::Pane;
use super::{draw, note, pane};
use crate::attach::driver::viewport::resize_cell_px;
use crate::attach::outcome::AttachError;
use crate::render::overlay::copy_mode::FAR;

impl Face {
    /// Fit everything to the session as it is now: which blocks are drawn
    /// and where, and a view of each. `false`: there is nothing to draw.
    pub(super) async fn settle(&mut self) -> Result<bool, Fault> {
        if self.link.mirror().is_gone() {
            return Ok(false);
        }
        let Some(view) = self.link.mirror().view() else {
            return Ok(true); // It is being read again.
        };
        self.own.settle(view);
        let Some(screen) = self.own.screen(view) else {
            return Ok(false);
        };
        let tiles = screen.tile(self.host(), Measure::CELLS);
        let mut wanted = Vec::new();
        for tile in &tiles.spots {
            let key = tile.spot.drawn;
            wanted.push((key, tile.area, Of::now(view, key), note::note(view, key)));
        }
        if self.focus != Some(screen.focus) {
            self.focus = Some(screen.focus);
            self.redraw();
        }
        if self.tiles != tiles {
            self.tiles = tiles;
            self.redraw_all();
        }
        let gone: Vec<_> = self
            .panes
            .extract_if(.., |block, _| !wanted.iter().any(|(key, ..)| key == block))
            .collect();
        for (_, mut pane) in gone {
            // One that is only asked for is closed when it opens.
            if let Some(close) = pane.shown.leave() {
                self.close(close).await?;
            }
        }
        let cell = resize_cell_px(&self.viewport);
        for (key, area, of, state) in wanted {
            let size = pane::cells(draw::place(area).1, cell);
            self.fit(key, &size, of).await?;
            let pane = self.panes.get_mut(&key);
            if pane.is_some_and(|pane| pane.notes(state)) {
                self.redraw();
            }
        }
        self.show().await?;
        Ok(true)
    }

    /// See that a block has a view, of this size.
    async fn fit(&mut self, key: BlockKey, size: &Size, of: Of) -> Result<(), Fault> {
        let pane = match self.panes.entry(key) {
            std::collections::btree_map::Entry::Occupied(had) => had.into_mut(),
            std::collections::btree_map::Entry::Vacant(new) => new.insert(Pane::new(size.clone())?),
        };
        if self.away.is_some() {
            return Ok(());
        }
        match pane.shown.fit(size, of) {
            Fit::Resize(to) if !self.only_looks => self.link.send(to).await?,
            Fit::Fits | Fit::Resize(_) => {}
            Fit::Open => {
                let request = self.link.number();
                let mut open = pane.shown.open(request, self.link.block(key)?);
                if self.only_looks {
                    open.size = None;
                    open.only_looks = Some(true);
                }
                pane.doing = None;
                pane.trouble = None;
                self.link.send(open).await?;
            }
        }
        Ok(())
    }

    async fn close(&mut self, close: ask::ViewClose) -> Result<(), Fault> {
        if self.away.is_some() {
            return Ok(());
        }
        Ok(self.link.send(close).await?)
    }

    /// Give a message to the pane that it is about, if it is about one.
    async fn show_in(&mut self, message: &ToClient) -> Result<Heard, Fault> {
        for (key, pane) in &mut self.panes {
            match pane.shown.hear(message).map_err(AttachError::from)? {
                Heard::Other => {}
                Heard::Quiet => return Ok(Heard::Quiet),
                Heard::Draw => {
                    self.redraw();
                    return Ok(Heard::Draw);
                }
                Heard::Opened => {
                    let (key, waiting) = (*key, pane.shown.waiting());
                    // The size may have changed since it was asked for, and
                    // what waits was typed after that.
                    self.settle().await?;
                    for event in waiting {
                        self.put(key, event).await?;
                    }
                    return Ok(Heard::Opened);
                }
            }
        }
        Ok(Heard::Other)
    }

    pub(super) async fn hear(&mut self, message: ToClient) -> Result<(), Fault> {
        if self.show_in(&message).await? != Heard::Other {
            if let ToClient::Output(output) = message {
                self.program_copied(output.stream)?;
            }
            return Ok(());
        }
        match message {
            ToClient::ViewOpened(answer) => {
                let stream = answer.stream;
                self.close(ask::ViewClose { stream }).await?;
            }
            ToClient::Failed(failed) => self.failed(&failed),
            ToClient::AppliedOk(done) if self.made(&done) || self.changed(&done) => {
                self.made_session(&done)?;
            }
            ToClient::HostViewed(answer) => self.host_viewed(&answer)?,
            ToClient::AppliedOk(done) => {
                let mut panes = self.panes.values_mut();
                let pane = panes.find(|pane| pane.doing == Some(done.request_id));
                if let Some(pane) = pane {
                    pane.doing = None;
                }
            }
            ToClient::EventSent(sent) => self.told(&sent)?,
            _ => {}
        }
        Ok(())
    }

    fn failed(&mut self, failed: &Failed) {
        let Some(id) = failed.request_id else {
            return;
        };
        if self.no_way(id, &failed.message) {
            return;
        }
        if self.not_made(id, &failed.message) || self.not_changed(id, &failed.message) {
            return;
        }
        for pane in self.panes.values_mut() {
            if pane.doing == Some(id) {
                pane.doing = None;
                pane.trouble = Some(format!("That did not work: {}", failed.message));
                return self.redraw();
            }
        }
    }

    /// Give a block input, or keep it for when its view is open.
    pub(super) async fn put(&mut self, key: BlockKey, event: InputEvent) -> Result<(), Fault> {
        let pane = self.panes.get_mut(&key);
        if let Some(Put::Send(typed)) = pane.map(|pane| pane.shown.put(event)) {
            let Typed {
                stream,
                act,
                format,
                bytes,
                ..
            } = typed;
            self.link.input(stream, act, format, bytes.0).await?;
        }
        Ok(())
    }

    /// Move through what a block showed before, and ask for what is older
    /// than what is here.
    pub(super) async fn scroll(&mut self, key: BlockKey, lines: isize) -> Result<(), Fault> {
        let Some(pane) = self.panes.get_mut(&key) else {
            return Ok(());
        };
        let older = if lines <= -FAR {
            pane.shown.scroll_to_top()
        } else {
            pane.shown.scroll(lines)
        };
        self.redraw();
        if let Some(older) = older {
            self.link.send(older).await?;
        }
        Ok(())
    }

    /// What enter does on a block that does not run: start it again, or end
    /// what is left of it. `false`: it runs, and enter is for it.
    pub(super) async fn enter(&mut self, key: BlockKey) -> Result<bool, Fault> {
        let view = self.link.mirror().view();
        let stopped = view.is_some_and(|view| note::note(view, key).is_some());
        let request = view.and_then(|view| note::request(view, key));
        let Some(pane) = self.panes.get_mut(&key).filter(|_| stopped) else {
            return Ok(false);
        };
        if let Some(request) = request
            && pane.doing.is_none()
            && self.away.is_none()
        {
            pane.trouble = None;
            pane.doing = Some(self.link.ask(&request).await?);
        }
        Ok(true)
    }
}
