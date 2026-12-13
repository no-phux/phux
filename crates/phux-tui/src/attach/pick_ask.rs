//! A `phux pick` running in the pane input reaches, offered as a picker that
//! filters as you type. The pick's `phux-ask` title carries its items; a row
//! (or Escape) commits `answer-pick`, which types the choice (or Escape) into
//! the pane, so the pick's own reader stays the only one and focus never
//! moves.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use phux_client_core::ask::{AskMarker, parse_ask_title};
use phux_config::keybind::ResolvedAction;
use phux_protocol::ResourceId;
use phux_protocol::input::key::KeyEvent;
use phux_protocol::input::mouse::MouseEvent;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;

use crate::attach::input_dispatch::run_action::ANSWER_PICK;
use crate::attach::pane_state::PaneSlot;
use crate::render::overlay::{OverlayCommand, OverlayState, RenderOverlay, SelectItem, SelectList};
use crate::render::{ChromeBreakpoints, Theme};

/// The pick on screen: its ask id, and whether it still asks.
#[derive(Default)]
pub(in crate::attach) struct PickAsks {
    shown: Option<(String, Arc<AtomicBool>)>,
}

impl PickAsks {
    /// Put the pick the input pane asks up, once per ask, after any other
    /// question; take it down once the pane stops asking. `true` when the
    /// overlay stack changed.
    pub(in crate::attach) fn settle(
        &mut self,
        overlays: &mut OverlayState,
        panes: &HashMap<ResourceId, PaneSlot>,
        focused: Option<&ResourceId>,
        theme: &Theme,
    ) -> bool {
        let pane = crate::attach::floating::paint_focus(panes, focused);
        let asking = pane
            .and_then(|pane| panes.get(pane))
            .and_then(|slot| parse_ask_title(&slot.last_title))
            .filter(AskMarker::is_pick);
        let changed = match self.shown.take() {
            Some((id, live)) if asking.as_ref().is_some_and(|marker| marker.id == id) => {
                self.shown = Some((id, live));
                return false;
            }
            Some((_, live)) => {
                live.store(false, Ordering::Release);
                overlays.dismiss_expired()
            }
            None => false,
        };
        let (Some(pane), Some(marker)) = (pane, asking) else {
            return changed;
        };
        if overlays.asking() {
            return changed;
        }
        let live = Arc::new(AtomicBool::new(true));
        overlays.push(Box::new(overlay(pane, &marker, Arc::clone(&live), theme)));
        self.shown = Some((marker.id, live));
        true
    }
}

/// The `answer-pick` for `pane`'s ask `id`: type `text`, or with none cancel.
fn answer(pane: &ResourceId, id: &str, text: Option<&str>) -> ResolvedAction {
    let mut args = BTreeMap::from([
        (
            "resource".to_owned(),
            toml::Value::String(phux_client::selector::format_terminal_id(pane)),
        ),
        ("id".to_owned(), toml::Value::String(id.to_owned())),
    ]);
    if let Some(text) = text {
        args.insert("text".to_owned(), toml::Value::String(text.to_owned()));
    }
    crate::attach::resolved(ANSWER_PICK, args)
}

/// The picker over `marker`'s items for `pane`, gone once `live` clears.
pub(in crate::attach) fn overlay(
    pane: &ResourceId,
    marker: &AskMarker,
    live: Arc<AtomicBool>,
    theme: &Theme,
) -> PickOverlay {
    let rows = marker
        .suggestions
        .iter()
        .map(|item| SelectItem::new(item.clone(), answer(pane, &marker.id, Some(item))))
        .collect();
    PickOverlay {
        list: SelectList::new(marker.question.clone(), rows, theme),
        cancel: answer(pane, &marker.id, None),
        live,
    }
}

/// A [`SelectList`] whose dismissal cancels the pick instead of leaving it
/// waiting.
pub(in crate::attach) struct PickOverlay {
    list: SelectList,
    cancel: ResolvedAction,
    live: Arc<AtomicBool>,
}

impl PickOverlay {
    fn settle(&self, command: OverlayCommand) -> OverlayCommand {
        match command {
            OverlayCommand::Dismiss => OverlayCommand::Commit(self.cancel.clone()),
            command => command,
        }
    }
}

impl RenderOverlay for PickOverlay {
    fn render(&self, area: Rect, buf: &mut Buffer) {
        self.list.render(area, buf);
    }

    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        let command = self.list.handle_key(key);
        self.settle(command)
    }

    fn handle_paste(&mut self, text: &str) {
        self.list.handle_paste(text);
    }

    fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayCommand {
        let command = self.list.handle_mouse(mouse);
        self.settle(command)
    }

    fn bounds(&self, area: Rect) -> Option<Rect> {
        self.list.bounds(area)
    }

    fn set_breakpoints(&mut self, bp: ChromeBreakpoints) {
        self.list.set_breakpoints(bp);
    }

    fn set_theme(&mut self, theme: &Theme) {
        self.list.set_theme(theme);
    }

    fn expired(&self) -> bool {
        !self.live.load(Ordering::Acquire)
    }

    fn asks(&self) -> bool {
        true
    }
}
