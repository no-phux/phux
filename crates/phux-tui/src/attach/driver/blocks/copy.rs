//! Copying what a pane shows, with the keys or with the pointer.
//!
//! The selection, its keys and how it looks are 1.x's copy mode. It is told
//! here what the pane has, and stays on its text when the pane moves. A search
//! looks in every line there is, also those that are not here yet.

use std::io;
use std::time::Instant;

use phux_client_core::shown::Picture;
use phux_core::block::BlockKey;
use phux_protocol::input::InputEvent;
use phux_protocol::input::key::ModSet;
use phux_protocol::input::mouse::{MouseAction, MouseButton, MouseEvent};

use super::face::{Face, Fault};
use super::pane::Pane;
use super::{draw, note};
use crate::attach::copy::{
    copy_to_host_clipboard, pick_match, search_terminal, viewport_row_cells, viewport_screen_top,
};
use crate::attach::render::TerminalRenderer;
use crate::render::overlay::{
    CopyMarks, CopyModeOverlay, CopySearchRequest, CopySearchResult, OverlayOutcome, OverlayState,
    ScreenSelectionPoint, SelectionGrab, SelectionMode, pointer_cell,
};

/// The pane that is copied from, and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Copying {
    pub(super) block: BlockKey,
    /// Its first cell on the host's screen.
    at: (u16, u16),
    size: (u16, u16),
    /// A search that waits for older lines.
    looks: Option<Looks>,
}

/// A search, and the row and column it starts from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Looks {
    needle: String,
    backward: bool,
    from: (u32, u16),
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
        let top = seen.and_then(|seen| viewport_screen_top(seen.terminal()));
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
        let Some(size) = self.copying.as_ref().map(|copying| copying.size) else {
            return;
        };
        if let Some(pane) = self.panes.get_mut(&block) {
            pane.shown.moved();
        }
        self.dialog.overlays.push(Box::new(how(size)));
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
        let looks = None;
        Some(Copying {
            block,
            at,
            size,
            looks,
        })
    }

    /// Keep the selection on its text when the pane scrolled, has another
    /// size, or was drawn anew. It ends when the pane is not there any more.
    pub(super) fn follow_copy(&mut self) {
        let Some(mut had) = self.copying.take() else {
            return;
        };
        let has_keyboard = self.focus == Some(had.block);
        let now = self.copied_from(had.block).filter(|_| has_keyboard);
        let pane = self.panes.get_mut(&had.block);
        let (Some(mut now), Some(pane)) = (now, pane) else {
            self.dialog.overlays.dismiss();
            self.end_copy();
            return;
        };
        let overlays = &mut self.dialog.overlays;
        let moved = pane.shown.moved();
        if now.size != had.size {
            overlays.on_viewport_resize(now.size.0, now.size.1);
            overlays.move_copy_rows(None);
        } else if moved != 0 {
            overlays.move_copy_rows(Some(moved));
        }
        if let Some(looks) = &mut had.looks {
            let row = i64::from(looks.from.0).saturating_add(moved).max(0);
            looks.from.0 = u32::try_from(row).unwrap_or(u32::MAX);
        }
        let ready = had.looks.take_if(|_| !pane.shown.waits_for_older());
        now.looks = had.looks;
        let top = pane
            .seen()
            .and_then(|seen| viewport_screen_top(seen.terminal()));
        if let Some(top) = top {
            overlays.set_copy_viewport_top(top);
        }
        self.copying = Some(now);
        if let Some(looks) = ready {
            self.find(had.block, &looks);
        }
    }

    fn end_copy(&mut self) {
        self.copying = None;
        self.redraw_all();
    }

    /// Everything the person does while they copy.
    pub(super) async fn copies(&mut self, event: InputEvent) -> Result<(), Fault> {
        self.follow_copy();
        let Some(from) = self.copying.clone() else {
            return Ok(());
        };
        let outcome = match event {
            InputEvent::Mouse(event) => self.dialog.overlays.handle_mouse(&from.within(&event)),
            event => self.dialog.hand(event),
        };
        self.redraw();
        self.copied(from.block, outcome).await?;
        if self.dialog.is_open() {
            self.follow_copy();
        } else {
            self.end_copy();
        }
        Ok(())
    }

    async fn copied(&mut self, block: BlockKey, outcome: OverlayOutcome) -> Result<(), Fault> {
        let outcome = match outcome {
            OverlayOutcome::ScrollViewport(lines) => return self.scroll(block, lines).await,
            OverlayOutcome::Search(asked) => return self.look_for(block, asked).await,
            other => other,
        };
        let seen = self.panes.get(&block).and_then(Pane::seen);
        let Some(terminal) = seen.map(Picture::terminal) else {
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
            _ => {}
        }
        Ok(())
    }

    /// Search now, or once every older line is here.
    async fn look_for(&mut self, block: BlockKey, asked: CopySearchRequest) -> Result<(), Fault> {
        let Some(pane) = self.panes.get_mut(&block) else {
            return Ok(());
        };
        let looks = Looks {
            needle: asked.needle,
            backward: asked.backward,
            from: (
                first_row(pane) + u32::from(asked.cursor_row),
                asked.cursor_col,
            ),
        };
        if let Some(older) = pane.shown.ask_for_older() {
            self.link.send(older).await?;
        }
        // The search itself follows, also when nothing is to be waited for.
        if let Some(copying) = &mut self.copying {
            copying.looks = Some(looks);
        }
        Ok(())
    }

    /// Go to what is looked for, in the lines that are here.
    fn find(&mut self, block: BlockKey, looks: &Looks) {
        let Some(pane) = self.panes.get_mut(&block) else {
            return;
        };
        let Some(seen) = pane.seen() else {
            return;
        };
        let rows = seen.extent().1;
        let is_short = seen.leaves_out() && !seen.is_other_screen();
        let matches = search_terminal(seen.terminal(), &looks.needle);
        let current = pick_match(&matches, looks.from, looks.backward);
        let hit = current.and_then(|at| Some((at, *matches.get(at)?)));
        let result = if let Some((current, hit)) = hit {
            if let Some(lines) = hit.scroll_from(first_row(pane), rows) {
                pane.shown.scroll(lines);
            }
            let top = first_row(pane);
            self.dialog.overlays.set_copy_viewport_top(top);
            CopySearchResult::Found {
                matches,
                current,
                top,
            }
        } else {
            if is_short {
                self.say("It may be in older lines, which are not here.".to_owned());
            }
            CopySearchResult::NotFound
        };
        self.dialog.overlays.apply_copy_search(result);
        self.redraw();
    }
}

/// The row of all its lines that a pane shows first.
fn first_row(pane: &Pane) -> u32 {
    let top = pane
        .seen()
        .and_then(|seen| viewport_screen_top(seen.terminal()));
    top.unwrap_or(0)
}

/// What is marked on the pane that is copied from.
pub(super) fn marks(copy: &OverlayState, pane: &Pane) -> CopyMarks {
    let others = pane
        .seen()
        .zip(copy.copy_search_view())
        .map(|(seen, view)| {
            let (cols, rows) = seen.extent();
            view.others_in(first_row(pane), rows, cols)
        });
    CopyMarks {
        matches: others.unwrap_or_default(),
        ..CopyMarks::selection(copy.copy_selection())
    }
}

impl Copying {
    /// Whether a search waits for older lines.
    pub(super) const fn is_looking(&self) -> bool {
        self.looks.is_some()
    }

    /// An event in the pane's own cells. One outside it is at its edge.
    fn within(&self, event: &MouseEvent) -> MouseEvent {
        MouseEvent {
            x: (event.x - f64::from(self.at.0)).max(0.0),
            y: (event.y - f64::from(self.at.1)).max(0.0),
            ..*event
        }
    }
}
