//! What a person changes of a session that is there: how large a pane is,
//! where a tab stands, what they are called, and that they end.
//!
//! What ends something, and what needs a name, is asked first. The dialog is
//! 1.x's, and stands for the tab or pane it was opened on, whatever is on
//! screen by the time it is answered.

use std::io;

use phux_client_core::blocks::{
    Divider, Done, Measure, NotDone, Outcome, Request, Spot, Then, Tiles, title,
};
use phux_core::block::{Axis, BlockKey, CloseTarget, LayoutNode, Share, Side, Split, TabKey};
use phux_core::{OperationId, SessionKey};
use phux_protocol::input::InputEvent;
use phux_protocol::v2::server::AppliedOk;

use super::acts::{Does, Place, What};
use super::face::{Face, Fault};
use crate::attach::copy::write_host_clipboard;
use crate::attach::input_dispatch::args::offset_index;
use crate::attach::resolved;
use crate::render::overlay::{ConfirmOverlay, OverlayOutcome, OverlayState, PromptOverlay};

/// What an open dialog is about.
#[derive(Debug, Clone, Copy)]
pub(super) enum About {
    Close(CloseTarget),
    Tab(TabKey),
    Session(SessionKey),
    /// What to do, of everything there is.
    Commands,
    /// Whether a program may copy.
    Copy,
}

/// The dialog on screen, if there is one.
#[derive(Default)]
pub(super) struct Dialog {
    pub(super) overlays: OverlayState,
    pub(super) about: Option<About>,
}

impl Dialog {
    /// Whether what is typed is for it. The popup with the keys takes none.
    pub(super) fn is_open(&self) -> bool {
        self.overlays.is_active() && !self.overlays.top_is_passthrough()
    }

    /// Give it what the person did.
    pub(super) fn hand(&mut self, event: InputEvent) -> OverlayOutcome {
        match event {
            InputEvent::Key(key) => self.overlays.handle_key(&key),
            InputEvent::Mouse(mouse) => self.overlays.handle_mouse(&mouse),
            InputEvent::Paste(paste) => {
                let text = String::from_utf8_lossy(&paste.data);
                self.overlays.handle_paste(&text);
                OverlayOutcome::None
            }
            _ => OverlayOutcome::None,
        }
    }
}

/// What a request is to a client that only needs to know it again.
fn operation(request: u32) -> OperationId {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&request.to_be_bytes());
    OperationId::from_bytes(bytes)
}

fn holds(node: &LayoutNode<Spot>, block: BlockKey) -> bool {
    let mut spots = node.leaves().into_iter();
    spots.any(|spot| spot.drawn == block || spot.member == block)
}

/// The innermost split along `axis` that `block` is in.
fn split_with(node: &LayoutNode<Spot>, block: BlockKey, axis: Axis) -> Option<&Split<Spot>> {
    let LayoutNode::Split(split) = node else {
        return None;
    };
    let mut sides = [&split.first, &split.second].into_iter();
    let side = sides.find(|side| holds(side, block))?;
    split_with(side, block, axis).or_else(|| (split.axis == axis).then_some(split))
}

/// Where a divider is along its axis.
const fn at(divider: &Divider) -> u32 {
    match divider.axis {
        Axis::Row => divider.area.x,
        Axis::Column => divider.area.y,
    }
}

fn between(tiles: &Tiles, blocks: (BlockKey, BlockKey)) -> Option<&Divider> {
    tiles
        .dividers
        .iter()
        .find(|divider| divider.between == blocks)
}

impl Face {
    /// Move the divider next to the block with the keyboard so many cells
    /// towards `side`, as 1.x does.
    pub(super) async fn resize(&mut self, side: Side, cells: u32) -> Result<(), Fault> {
        let (Some(view), Some(focus)) = (self.link.mirror().view(), self.focus) else {
            return Ok(());
        };
        let screen = self.own.screen(view);
        let split = screen
            .as_ref()
            .and_then(|screen| split_with(&screen.layout, focus, side.axis()));
        let divider = split.and_then(|split| {
            let mut dividers = self.tiles.dividers.iter();
            dividers.find(|divider| {
                let (a, b) = divider.between;
                divider.axis == split.axis && holds(&split.first, a) && holds(&split.second, b)
            })
        });
        let Some(divider) = divider.copied() else {
            self.say("There is no pane beside this one to resize it against.".to_owned());
            return Ok(());
        };
        let to = if side.is_first() {
            at(&divider).saturating_sub(cells)
        } else {
            at(&divider).saturating_add(cells)
        };
        if self.put_divider(divider.between, to) {
            self.share_divider(divider.between).await?;
        }
        Ok(())
    }

    /// Draw a divider at this place, or as near as the panes beside it
    /// allow. Only here, until it is shared. Whether it moved.
    pub(super) fn put_divider(&mut self, blocks: (BlockKey, BlockKey), to: u32) -> bool {
        let host = self.host();
        let (Some(view), Some(divider)) = (self.link.mirror().view(), between(&self.tiles, blocks))
        else {
            return false;
        };
        let mut own = self.own.clone();
        // The first says how far it can go, and the second goes there.
        let mut had = *divider;
        for to in [Some(to), None] {
            let to = to.unwrap_or_else(|| at(&had));
            own.set_divider(view, blocks.0, blocks.1, share_at(&had, to));
            let tiles = own
                .screen(view)
                .map(|screen| screen.tile(host, Measure::CELLS));
            let Some(now) = tiles.as_ref().and_then(|tiles| between(tiles, blocks)) else {
                return false;
            };
            had = *now;
        }
        let moved = at(&had) != at(divider);
        if moved {
            self.own = own;
        }
        moved
    }

    /// Have everyone see a divider where it is here.
    pub(super) async fn share_divider(
        &mut self,
        blocks: (BlockKey, BlockKey),
    ) -> Result<(), Fault> {
        let host = self.host();
        let view = self.link.mirror().view();
        let screen = view.and_then(|view| self.own.screen(view));
        let tiles = screen.map(|screen| screen.tile(host, Measure::CELLS));
        let share = tiles.as_ref().and_then(|tiles| {
            let divider = between(tiles, blocks)?;
            Some(share_at(divider, at(divider)))
        });
        let Some(share) = share else {
            return Ok(());
        };
        if self.away.is_some() {
            self.own.forget_divider(blocks.0, blocks.1);
            return Ok(());
        }
        let request = Request::divider(blocks.0, blocks.1, share);
        let request = self.ask(&request).await?;
        let then = Then::Divider(blocks.0, blocks.1);
        self.own.asked(operation(request), then);
        Ok(())
    }

    /// Put the tab on screen somewhere else in the row.
    pub(super) async fn move_tab(&mut self, to: Place) -> Result<(), Fault> {
        let Some(view) = self.link.mirror().view() else {
            return Ok(());
        };
        let shown = self.own.screen(view).and_then(|screen| screen.tab);
        let place = view.tabs().position(|tab| Some(tab.key) == shown);
        let (Some(tab), Some(from)) = (shown, place) else {
            return Ok(());
        };
        let len = view.tabs().count();
        let to = match to {
            Place::At(to) => to.min(len.saturating_sub(1)),
            Place::Further(by) => offset_index(from, by, len),
        };
        let Some(index) = u16::try_from(to).ok().filter(|_| to != from) else {
            return Ok(());
        };
        let request = Request::move_tab(tab, view.session().key, index);
        self.change(&request).await
    }

    /// Ask whether to end this, and say what ends with it.
    pub(super) fn ask_to_close(&mut self, what: What) {
        let (Some(view), Some(focus), None) = (self.link.mirror().view(), self.focus, &self.away)
        else {
            return;
        };
        let tab = self.own.screen(view).and_then(|screen| screen.tab);
        let (target, action, verb) = match (what, tab) {
            (What::Pane, _) => (CloseTarget::Block(focus), "kill-pane", "Kill pane"),
            (What::Tab, Some(tab)) => (CloseTarget::Tab(tab), "close-tab", "Kill tab"),
            (What::Tab, None) => return,
            (What::Session, _) => {
                let session = CloseTarget::Session(view.session().key);
                (session, "kill-session", "Kill session")
            }
        };
        let along = view.takes_along(target);
        let mut lines = vec![match target {
            CloseTarget::Tab(tab) => {
                let name = view.tab(tab).and_then(|tab| tab.name.clone());
                ConfirmOverlay::ends_in_tab(&plain(&name.unwrap_or_default()), along.ends.len())
            }
            CloseTarget::Session(_) => {
                let name = plain(&view.session().name);
                format!("End session {name} and everything that runs in it.")
            }
            CloseTarget::Block(_) => {
                format!("End {} and what runs in it.", plain(&title(view, focus)))
            }
        }];
        let others = along.ends.len().saturating_sub(1);
        if what == What::Pane && others > 0 {
            lines.push(format!("{others} more that belong to it end too."));
        }
        if !along.stays.is_empty() {
            let stays = along.stays.len();
            lines.push(format!("{stays} on other hosts only leave the screen."));
        }
        let action = resolved(action, std::collections::BTreeMap::new());
        let theme = &self.person.theme;
        let dialog = ConfirmOverlay::destructive_action(verb, verb, lines, action, theme);
        self.dialog.about = Some(About::Close(target));
        self.dialog.overlays.push(Box::new(dialog));
        self.redraw_all();
    }

    /// Give the tab on screen a name. Without one the person is asked.
    pub(super) async fn rename_tab(&mut self, name: Option<String>) -> Result<(), Fault> {
        let (Some(view), None) = (self.link.mirror().view(), &self.away) else {
            return Ok(());
        };
        let Some(tab) = self.own.screen(view).and_then(|screen| screen.tab) else {
            return Ok(());
        };
        if name.is_some() {
            return self.change(&Request::rename_tab(tab, name)).await;
        }
        let had = view.tab(tab).and_then(|tab| tab.name.clone());
        let dialog = PromptOverlay::rename_window(&had.unwrap_or_default(), &self.person.theme);
        self.prompt(About::Tab(tab), dialog);
        Ok(())
    }

    /// The same for the session.
    pub(super) async fn rename_session(&mut self, name: Option<String>) -> Result<(), Fault> {
        let (Some(view), None) = (self.link.mirror().view(), &self.away) else {
            return Ok(());
        };
        let session = view.session().key;
        if let Some(name) = name {
            return self.change(&Request::rename_session(session, name)).await;
        }
        let dialog = PromptOverlay::rename_session(&view.session().name, &self.person.theme);
        self.prompt(About::Session(session), dialog);
        Ok(())
    }

    pub(super) fn prompt(&mut self, about: About, dialog: PromptOverlay) {
        self.dialog.about = Some(about);
        self.dialog.overlays.push(Box::new(dialog));
        self.redraw_all();
    }

    /// Everything that is typed is for the dialog while there is one. A
    /// command that was chosen is returned.
    pub(super) async fn answer(&mut self, event: InputEvent) -> Result<Option<Does>, Fault> {
        let outcome = self.dialog.hand(event);
        self.redraw_all();
        let action = match outcome {
            OverlayOutcome::RunAction(action) => action,
            OverlayOutcome::SetClipboard(text) => {
                write_host_clipboard(&mut io::stdout().lock(), &text.0)?;
                return Ok(None);
            }
            _ => {
                let is_over = !self.dialog.overlays.is_active();
                if is_over && matches!(self.dialog.about, Some(About::Copy)) {
                    self.person.says.denied();
                }
                return Ok(None);
            }
        };
        let about = self.dialog.about.take();
        if matches!(about, Some(About::Commands)) {
            return Ok(Some(self.person.keys.act(&action)));
        }
        let name = action.args.get("name").and_then(toml::Value::as_str);
        let request = match (about, name) {
            (Some(About::Close(target)), _) => Request::close(target, 0),
            (Some(About::Tab(tab)), Some(name)) => Request::rename_tab(tab, Some(name.to_owned())),
            (Some(About::Session(session)), Some(name)) => {
                Request::rename_session(session, name.to_owned())
            }
            _ => return Ok(None),
        };
        self.change(&request).await?;
        Ok(None)
    }

    async fn change(&mut self, request: &Request) -> Result<(), Fault> {
        if self.away.is_none() {
            self.ask(request).await?;
        }
        Ok(())
    }

    /// Ask for something that the person is told of if it can't be done.
    pub(super) async fn ask(&mut self, request: &Request) -> Result<u32, Fault> {
        let request = self.link.ask(request).await?;
        self.asked.push(request);
        Ok(request)
    }

    /// An answer. Whether it is to something the person changed.
    pub(super) fn changed(&mut self, done: &AppliedOk) -> bool {
        if !self.was_asked(done.request_id) {
            return false;
        }
        let views = done.applied.views.iter();
        let views = views.map(|at| (SessionKey::from_bytes(*at.session.as_bytes()), at.view));
        let result = Ok(Done {
            views: views.collect(),
            ..Done::default()
        });
        self.answered(done.request_id, result);
        true
    }

    pub(super) fn not_changed(&mut self, request: u32, why: &str) -> bool {
        let is_it = self.was_asked(request);
        if is_it {
            self.answered(request, Err(NotDone::Unknown));
            self.say(format!("That did not work: {why}"));
        }
        is_it
    }

    pub(super) fn was_asked(&mut self, request: u32) -> bool {
        self.asked.extract_if(.., |asked| *asked == request).count() > 0
    }

    fn answered(&mut self, request: u32, result: Result<Done, NotDone>) {
        if let Some(view) = self.link.mirror().view() {
            let operation = operation(request);
            self.own.answered(view, &Outcome { operation, result });
        }
    }
}

fn share_at(divider: &Divider, to: u32) -> Share {
    // Only the one along its axis counts.
    divider.share_at(to, to)
}

/// A program chooses its title. It is only to be read.
pub(super) fn plain(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}
