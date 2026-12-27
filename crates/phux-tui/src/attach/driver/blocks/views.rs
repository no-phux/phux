//! The view of every block that is drawn, and what goes in and out of them.

use phux_client_core::blocks::Measure;
use phux_core::block::{BlockKey, RunState};
use phux_protocol::ids::StreamId;
use phux_protocol::input::InputEvent;
use phux_protocol::v2::client as ask;
use phux_protocol::v2::server::{EndWhy, Failed, ToClient, ViewOpened};
use phux_protocol::v2::terminal::{act_of, event_bytes, older_bytes};
use phux_protocol::v2::{Data, Size};

use super::face::{Face, Fault};
use super::pane::{Of, Pane, View};
use super::{draw, note, pane};
use crate::attach::driver::viewport::resize_cell_px;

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
            let run = view.block(key).and_then(|block| block.run.as_ref());
            // A block that is about to start has nothing to look at.
            let starts = run.is_none_or(|run| run.state == RunState::Starting);
            let of = (run.map(|run| run.id), starts);
            wanted.push((key, tile.area, of, note::note(view, key)));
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
        for (_, pane) in gone {
            // One that is only asked for is closed when it opens.
            if let View::Open { stream, .. } = pane.view {
                self.close(stream).await?;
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
        match pane.view {
            View::Open { stream, .. } if pane.size != *size => {
                pane.size = size.clone();
                if self.only_looks {
                    return Ok(());
                }
                let size = size.clone();
                Ok(self
                    .link
                    .send(ask::Resize {
                        stream,
                        size,
                        scale: None,
                    })
                    .await?)
            }
            // A view that is only asked for gets its size when it opens.
            View::Open { .. } | View::Asked(_) => Ok(()),
            View::Over if pane.of == of => Ok(()),
            View::None | View::Over => {
                let request = self.link.number();
                pane.asked(request, of, size.clone());
                let block = self.link.block(key)?;
                let open = pane::open(request, block, size.clone(), self.only_looks);
                Ok(self.link.send(open).await?)
            }
        }
    }

    async fn close(&mut self, stream: StreamId) -> Result<(), Fault> {
        if self.away.is_some() {
            return Ok(());
        }
        Ok(self.link.send(ask::ViewClose { stream }).await?)
    }

    fn of_stream(&mut self, on: StreamId) -> Option<&mut Pane> {
        self.panes
            .values_mut()
            .find(|pane| matches!(pane.view, View::Open { stream, .. } if stream == on))
    }

    pub(super) async fn hear(&mut self, message: ToClient) -> Result<(), Fault> {
        match message {
            ToClient::ViewOpened(answer) => self.opened(&answer).await?,
            ToClient::Failed(failed) => self.failed(failed),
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
                self.program_copied(output.stream)?;
            }
            ToClient::ViewRefused(refused) if refused.input.is_some() => {
                if let Some(pane) = self.of_stream(refused.stream) {
                    let why = refused.message;
                    pane.lost = Some(format!("Not all that was typed arrived: {why}."));
                    self.redraw();
                }
            }
            ToClient::ViewEnd(end) => {
                if let Some(pane) = self.of_stream(end.stream) {
                    pane.over(end.message.unwrap_or_else(|| over(end.why).to_owned()));
                    self.redraw();
                }
            }
            ToClient::EventSent(sent) => self.told(&sent)?,
            _ => {}
        }
        Ok(())
    }

    async fn opened(&mut self, answer: &ViewOpened) -> Result<(), Fault> {
        let mut panes = self.panes.iter_mut();
        let asked = panes.find(|(_, pane)| pane.view == View::Asked(answer.request_id));
        let Some((key, pane)) = asked else {
            return self.close(answer.stream).await;
        };
        pane.opened(answer);
        let (key, waiting) = (*key, std::mem::take(&mut pane.waiting));
        // The size may have changed since it was asked for, and what waits
        // was typed after that.
        self.settle().await?;
        for event in waiting {
            self.put(key, event).await?;
        }
        Ok(())
    }

    fn failed(&mut self, failed: Failed) {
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
            if pane.view == View::Asked(id) {
                pane.over(failed.message);
                return self.redraw();
            }
            if pane.doing == Some(id) {
                pane.doing = None;
                pane.trouble = Some(format!("That did not work: {}", failed.message));
                return self.redraw();
            }
        }
    }

    /// Give a block input, or keep it for when its view is open.
    pub(super) async fn put(&mut self, key: BlockKey, event: InputEvent) -> Result<(), Fault> {
        let Some(pane) = self.panes.get_mut(&key) else {
            return Ok(());
        };
        pane.lost = None;
        match pane.view {
            View::Asked(_) => pane.wait(event),
            View::Open {
                stream,
                events: Some(format),
            } if self.away.is_none() => {
                let bytes = event_bytes(&event);
                let put = self.link.input(stream, act_of(&event), format, bytes);
                put.await?;
            }
            View::Open { .. } | View::None | View::Over => {}
        }
        Ok(())
    }

    /// Move through what a block showed before, and ask for what is older
    /// than what is here.
    pub(super) async fn scroll(&mut self, key: BlockKey, lines: isize) -> Result<(), Fault> {
        let Some(pane) = self.panes.get_mut(&key) else {
            return Ok(());
        };
        let wants_older = pane.scroll(lines);
        self.redraw();
        if wants_older {
            self.send_for_older(key).await?;
        }
        Ok(())
    }

    /// Ask for the older lines that a pane wants.
    pub(super) async fn send_for_older(&mut self, key: BlockKey) -> Result<(), Fault> {
        let view = self.panes.get(&key).map(|pane| pane.view);
        if let Some(View::Open { stream, .. }) = view
            && self.away.is_none()
        {
            let bytes = Data(older_bytes(0));
            self.link.send(ask::ViewUp { stream, bytes }).await?;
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
