//! New blocks: beside another one, or in a tab of their own.
//!
//! What is typed after the keys that open one is for it, so that is kept
//! until it is here.

use std::path::PathBuf;
use std::time::Duration;

use phux_client_core::blocks::{Area, Measure, OpenTab, Request};
use phux_core::block::{BlockKey, PlaceAt, Side};
use phux_protocol::input::InputEvent;
use phux_protocol::v2::server::AppliedOk;
use tokio::time::Instant;

use super::face::{Face, Fault};
use super::shell;
use phux_client_core::shown::MOST_WAITING;

/// How long what is typed waits for a new block.
const PATIENCE: Duration = Duration::from_secs(5);

/// The least cells, across or down, of a block that is to be split: the
/// line between, and two on each side of it.
const ROOM: u32 = 5;

/// A block that was asked for.
pub(super) struct Opens {
    request: u32,
    /// When to give up waiting for it.
    pub(super) until: Instant,
    /// The block, and the session's view that has it, if it has it at all.
    made: Option<(BlockKey, Option<u64>)>,
    /// What came after the keys that opened it.
    held: Vec<InputEvent>,
}

impl Opens {
    pub(super) fn hold(&mut self, event: InputEvent) {
        if self.held.len() < MOST_WAITING {
            self.held.push(event);
        }
    }
}

impl Face {
    /// Split the block with the keyboard, and put a shell on this side.
    pub(super) async fn split(&mut self, side: Side) -> Result<(), Fault> {
        let host = self.host();
        let (Some(view), Some(focus), None) = (self.link.mirror().view(), self.focus, &self.away)
        else {
            return Ok(());
        };
        // As large as it is beside the others.
        self.own.zoom(view, false);
        let tiles = self
            .own
            .screen(view)
            .map(|screen| screen.tile(host, Measure::CELLS));
        let mut spots = tiles.iter().flat_map(|tiles| &tiles.spots);
        let tile = spots.find(|tile| tile.spot.drawn == focus);
        let Some(tile) = tile.filter(|tile| has_room(tile.area, side)) else {
            self.say("There is no room for another pane here.".to_owned());
            return Ok(());
        };
        let at = PlaceAt::Beside {
            block: tile.spot.member,
            side,
            share: None,
        };
        let request = Request::open(&shell(self.directory())?, at, None);
        self.opens(&request).await
    }

    /// Open a tab with a shell.
    pub(super) async fn new_tab(&mut self) -> Result<(), Fault> {
        let (Some(view), None) = (self.link.mirror().view(), &self.away) else {
            return Ok(());
        };
        let index = self.person.tab_goes_next.then(|| {
            let shown = self.own.screen(view)?.tab?;
            let at = view.tabs().position(|tab| tab.key == shown)?;
            u16::try_from(at + 1).ok()
        });
        let tab = OpenTab::of(shell(self.directory())?);
        let request = Request::open_tab(view.session().key, index.flatten(), &tab);
        self.opens(&request).await
    }

    async fn opens(&mut self, request: &Request) -> Result<(), Fault> {
        self.opens = Some(Opens {
            request: self.link.ask(request).await?,
            until: Instant::now() + PATIENCE,
            made: None,
            held: Vec::new(),
        });
        Ok(())
    }

    /// Where the block with the keyboard is now, if that is still there.
    pub(super) fn directory(&self) -> Option<PathBuf> {
        let live = self.link.mirror().view()?.live_of(self.focus?)?;
        let directory = live.status.as_ref()?.directory.as_ref()?;
        Some(PathBuf::from(directory)).filter(|path| path.is_dir())
    }

    /// An answer. Whether it is about the block that was asked for.
    pub(super) fn made(&mut self, done: &AppliedOk) -> bool {
        let opens = self.opens.as_mut();
        let Some(opens) = opens.filter(|opens| opens.request == done.request_id) else {
            return false;
        };
        let session = self.link.mirror().view().map(|view| view.session().key);
        let mut views = done.applied.views.iter();
        let by = views
            .find(|at| session.is_some_and(|session| session.as_bytes() == at.session.as_bytes()));
        let block = done.applied.blocks.first();
        opens.made = block.map(|made| {
            let block = BlockKey::from_bytes(*made.block.block.as_bytes());
            (block, by.map(|at| at.view))
        });
        if opens.made.is_none() {
            self.opens = None;
        }
        true
    }

    /// The block that was asked for can't be had. What was typed for it is
    /// not for any other.
    pub(super) fn not_made(&mut self, request: u32, why: &str) -> bool {
        let is_it = |opens: &mut Opens| opens.request == request;
        let is_it = self.opens.take_if(is_it).is_some();
        if is_it {
            self.say(format!("That did not work: {why}"));
        }
        is_it
    }

    /// Give the new block the keyboard once it is here. What was typed for
    /// it meanwhile.
    pub(super) fn landed(&mut self) -> Vec<InputEvent> {
        let made = self.opens.as_ref().and_then(|opens| opens.made);
        let (Some((block, by)), Some(view)) = (made, self.link.mirror().view()) else {
            return Vec::new();
        };
        if self.own.focus(view, block) {
            let opens = self.opens.take();
            return opens.map_or_else(Vec::new, |opens| opens.held);
        }
        if by.is_some_and(|by| view.view() >= by) {
            self.opens = None;
            self.say("What was opened ended at once.".to_owned());
        }
        Vec::new()
    }

    /// It takes too long. What is typed from now on is for what is here.
    pub(super) fn give_up(&mut self) {
        let Some(opens) = self.opens.take() else {
            return;
        };
        if let (Some((block, _)), Some(view)) = (opens.made, self.link.mirror().view()) {
            self.own.focus_when_here(view, block);
        }
        let left_out = if opens.held.is_empty() {
            ""
        } else {
            " What was typed for it is left out."
        };
        self.say(format!("What was asked for is not here yet.{left_out}"));
    }
}

const fn has_room(area: Area, side: Side) -> bool {
    match side {
        Side::Left | Side::Right => area.width >= ROOM,
        Side::Above | Side::Below => area.height >= ROOM,
    }
}
