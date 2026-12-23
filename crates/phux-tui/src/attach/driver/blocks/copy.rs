//! Copying what a pane shows, with the keys or with the pointer.
//!
//! The selection, its keys and how it looks are 1.x's copy mode. It is told
//! here what the pane has, and stays on its text when the pane moves.

use std::io;
use std::time::Instant;

use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::ModSet;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};

use super::face::{Face, Fault};
use super::pane::Pane;
use super::{draw, note};
use crate::attach::copy::{copy_to_host_clipboard, viewport_row_cells, viewport_screen_top};
use crate::attach::render::TerminalRenderer;
use crate::render::overlay::{
    CopyModeOverlay, OverlayOutcome, ScreenSelectionPoint, SelectionGrab, SelectionMode,
    pointer_cell,
};

/// The pane that is copied from, and where it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Copying {
    pub(super) block: BlockKey,
    /// Its first cell on the host's screen.
    at: (u16, u16),
    size: (u16, u16),
}

impl Face {
    /// The keys are for copying from now on. The cursor starts where the
    /// program's is.
    pub(super) fn copy_with_keys(&mut self, block: BlockKey) {
        let pane = self.panes.get(&block).filter(|pane| pane.seen().is_some());
        if let Some(pane) = pane {
            let (row, col) = pane.renderer.last_cursor_local().unwrap_or((0, 0));
            self.copy(block, |(cols, rows)| {
                CopyModeOverlay::new(row, col, cols, rows)
            });
        }
    }

    /// A press on a pane whose program did not ask for the pointer, or with
    /// control, starts a selection. Whether this one did.
    pub(super) fn copy_with_pointer(&mut self, block: BlockKey, event: &MouseEvent) -> bool {
        let is_left = (event.action, event.button) == (MouseAction::Press, MouseButton::Left);
        // What a program that ended had asked for is not for anyone.
        let view = self.link.mirror().view();
        let stopped = view.is_some_and(|view| note::note(view, block).is_some());
        let seen = self.panes.get(&block).and_then(Pane::seen);
        let is_ours = seen.is_some_and(|seen| {
            stopped || !seen.takes_pointer() || event.mods.contains(ModSet::CTRL)
        });
        let Some(from) = self.copied_from(block).filter(|_| is_left && is_ours) else {
            return false;
        };
        let event = from.within(event);
        let (row, col) = (pointer_cell(event.y), pointer_cell(event.x));
        let row = row.min(from.size.1.saturating_sub(1));
        let col = col.min(from.size.0.saturating_sub(1));
        let top = seen.and_then(|seen| viewport_screen_top(&seen.terminal));
        let overlays = &mut self.dialog.overlays;
        let grab = match overlays.count_click(&block, col, row, Instant::now()) {
            2 => Some(SelectionGrab::Word),
            3 => Some(SelectionGrab::Line),
            _ => None,
        };
        self.copy(block, |(cols, rows)| {
            let mut copy = CopyModeOverlay::new(row, col, cols, rows);
            if let Some(top) = top {
                let row = top.saturating_add(u32::from(row));
                copy.set_mouse_anchor_screen(ScreenSelectionPoint { col, row });
            }
            if event.mods.contains(ModSet::ALT) {
                copy.mode = SelectionMode::Rect;
            }
            copy.set_click_grab(grab);
            copy
        });
        let _ = self.dialog.overlays.handle_mouse(&event);
        self.pointer.taken();
        true
    }

    fn copy(&mut self, block: BlockKey, how: impl FnOnce((u16, u16)) -> CopyModeOverlay) {
        self.copying = self.copied_from(block);
        let Some(copying) = self.copying else {
            return;
        };
        if let Some(pane) = self.panes.get_mut(&block) {
            pane.moved = 0;
        }
        self.dialog.overlays.push(Box::new(how(copying.size)));
        self.follow_copy();
        self.redraw();
    }

    /// Where a pane is, if it shows something.
    fn copied_from(&self, block: BlockKey) -> Option<Copying> {
        let extent = self.panes.get(&block)?.seen()?.extent();
        let mut spots = self.tiles.spots.iter();
        let tile = spots.find(|tile| tile.spot.drawn == block)?;
        let (at, size) = draw::place(tile.area);
        let (at, size) = TerminalRenderer::inner(at, size, extent);
        Some(Copying { block, at, size })
    }

    /// Keep the selection on its text when the pane scrolled, has another
    /// size, or was drawn anew. It ends when the pane is not there any more.
    pub(super) fn follow_copy(&mut self) {
        let Some(had) = self.copying else {
            return;
        };
        let has_keyboard = self.focus == Some(had.block);
        let now = self.copied_from(had.block).filter(|_| has_keyboard);
        let pane = self.panes.get_mut(&had.block);
        let (Some(now), Some(pane)) = (now, pane) else {
            self.dialog.overlays.dismiss();
            self.end_copy();
            return;
        };
        let overlays = &mut self.dialog.overlays;
        let moved = std::mem::take(&mut pane.moved);
        if now.size != had.size {
            overlays.on_viewport_resize(now.size.0, now.size.1);
            overlays.move_copy_rows(None);
        } else if moved != 0 {
            overlays.move_copy_rows(Some(moved));
        }
        let top = pane
            .seen()
            .and_then(|seen| viewport_screen_top(&seen.terminal));
        if let Some(top) = top {
            overlays.set_copy_viewport_top(top);
        }
        self.copying = Some(now);
    }

    fn end_copy(&mut self) {
        self.copying = None;
        self.redraw_all();
    }

    /// Everything the person does while they copy.
    pub(super) async fn copies(&mut self, event: InputEvent) -> Result<(), Fault> {
        self.follow_copy();
        let Some(from) = self.copying else {
            return Ok(());
        };
        let outcome = match event {
            InputEvent::Mouse(event) => self.dialog.overlays.handle_mouse(&from.within(&event)),
            event => self.dialog.hand(event),
        };
        self.redraw();
        self.copied(from, outcome).await?;
        if self.dialog.is_open() {
            self.follow_copy();
        } else {
            self.end_copy();
        }
        Ok(())
    }

    async fn copied(&mut self, from: Copying, outcome: OverlayOutcome) -> Result<(), Fault> {
        if let OverlayOutcome::ScrollViewport(lines) = outcome {
            return self.scroll(from.block, lines).await;
        }
        let seen = self.panes.get(&from.block).and_then(Pane::seen);
        let Some(terminal) = seen.map(|seen| &seen.terminal) else {
            return Ok(());
        };
        match outcome {
            OverlayOutcome::Copy(what) => {
                let lines = copy_to_host_clipboard(&mut io::stdout().lock(), terminal, what)?;
                if lines > 0 {
                    let plural = if lines == 1 { "" } else { "s" };
                    self.say(format!("Copied {lines} line{plural}."));
                }
            }
            OverlayOutcome::Motion(asked) => {
                let rows = 0..asked.pane_rows;
                let rows = rows.map(|row| viewport_row_cells(terminal, row, asked.pane_cols));
                let rows: Vec<_> = rows.collect();
                self.dialog.overlays.apply_copy_motion(asked.motion, &rows);
            }
            OverlayOutcome::Search(_) => {
                self.say("This terminal UI has no search yet.".to_owned());
            }
            _ => {}
        }
        Ok(())
    }
}

impl Copying {
    /// An event in the pane's own cells. One outside it is at its edge.
    fn within(&self, event: &MouseEvent) -> MouseEvent {
        MouseEvent {
            x: (event.x - f64::from(self.at.0)).max(0.0),
            y: (event.y - f64::from(self.at.1)).max(0.0),
            ..*event
        }
    }
}
