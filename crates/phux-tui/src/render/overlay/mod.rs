//! Overlay layer: modals, the action finder, and pickers.
//!
//! `OverlayState` is a stack: the top captures input and pauses pane
//! flushes; dismiss triggers a full repaint.

use std::io::{self, Write};

use phux_protocol::input::key::KeyEvent;
use phux_protocol::input::mouse::MouseEvent;
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;

use crate::render::{ChromeBreakpoints, Theme};
pub(crate) use emit::emit_buffer;
use emit::emit_buffer_clipped;
#[cfg(test)]
use emit::emit_row_span;

mod command;
pub(crate) mod confirm;
pub(crate) mod copy_mode;
pub(crate) mod dialog;
mod dismiss;
mod emit;
pub(crate) mod line_edit;
pub(crate) mod menu;
pub(crate) mod pane_picks;
pub(crate) mod path_picker;
pub(crate) mod prompt;
pub(crate) mod select_list;
pub mod selection;
// The settings page.
pub(crate) mod settings;
pub(crate) mod toast;
pub mod which_key;
pub(crate) mod widgets;

pub(crate) use command::{OverlayCommand, OverlayOutcome};
pub(crate) use confirm::{ConfirmOverlay, SharedTarget};
pub(crate) use copy_mode::{
    CopyModeOverlay, CopyMotion, CopyMotionRequest, CopySearchRequest, CopySearchResult,
    CopySearchView,
};
pub(crate) use menu::{ContextMenu, MenuRow};
pub(crate) use pane_picks::{PaneNumbers, SidebarCursor};
pub(crate) use path_picker::PathPicker;
pub(crate) use prompt::PromptOverlay;
pub(crate) use select_list::{SelectItem, SelectList};
pub(crate) use settings::SettingsOverlay;
// The shared copy-mode selection contract: the selection UX and
// the renderer import these from one owner so they cannot disagree.
pub(crate) use selection::{
    CopyMarks, CopyRequest, ScreenSelectionPoint, SearchMatch, SelectionGrab, SelectionMode,
    SelectionRect,
};
pub(crate) use toast::ToastOverlay;
pub(crate) use which_key::WhichKeyOverlay;

/// Test double: records every key handed to it and never dismisses.
#[cfg(test)]
pub(crate) struct RecordingOverlay {
    pub(crate) keys: std::rc::Rc<std::cell::RefCell<Vec<KeyEvent>>>,
}

#[cfg(test)]
impl RenderOverlay for RecordingOverlay {
    fn render(&self, _area: Rect, _buf: &mut Buffer) {}
    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand {
        self.keys.borrow_mut().push(key.clone());
        OverlayCommand::Stay
    }
}

/// A chrome-layer overlay rendered above pane interiors.
///
/// It paints into a ratatui [`Buffer`] over the viewport and takes protocol input atoms
/// (ADR-0006/0008), deciding when it is done via [`OverlayCommand`].
pub(crate) trait RenderOverlay: std::any::Any {
    /// Paint into `buf` covering `area` (usually the full viewport).
    fn render(&self, area: Rect, buf: &mut Buffer);

    /// React to a key: [`OverlayCommand::Dismiss`] closes, `Stay` consumes.
    fn handle_key(&mut self, key: &KeyEvent) -> OverlayCommand;

    /// Insert clipboard text literally (control characters already removed);
    /// overlays without a text field ignore it.
    fn handle_paste(&mut self, _text: &str) {}

    /// React to a mouse event (most modals ignore pointer input).
    fn handle_mouse(&mut self, _mouse: &MouseEvent) -> OverlayCommand {
        OverlayCommand::Stay
    }

    /// The painted region inside `area`, or `None` for a full-viewport
    /// overlay. A bounded overlay floats: the driver repaints the live panes
    /// and emits only this region on top.
    fn bounds(&self, _area: Rect) -> Option<Rect> {
        None
    }

    /// A display-only overlay (which-key) that never captures input: the
    /// dispatcher dismisses it and processes the event as if it were absent.
    fn is_input_passthrough(&self) -> bool {
        false
    }

    /// Adopt the attach-wide `[chrome]` breakpoints (stamped by
    /// [`OverlayState::push`]); overlays not using `centered_panel` ignore it.
    fn set_breakpoints(&mut self, _bp: ChromeBreakpoints) {}

    /// Adopt a reloaded [`Theme`] (overlays copy their colors at
    /// construction; the settings page shows theme edits live).
    fn set_theme(&mut self, _theme: &Theme) {}

    /// Whether it stopped being answerable: [`OverlayState::dismiss_expired`]
    /// drops it.
    fn expired(&self) -> bool {
        false
    }

    /// Whether this overlay's geometry survives a viewport resize. The
    /// pointer-pinned context menu does not, and is dropped on SIGWINCH.
    fn survives_resize(&self) -> bool {
        true
    }

    /// Whether it asks for an answer: another question waits its turn.
    fn asks(&self) -> bool {
        false
    }

    /// Re-derive cached geometry from the focused pane's new size after a
    /// resize (copy-mode clamps its cursor and edges); default no-op.
    fn on_viewport_resize(&mut self, _pane_cols: u16, _pane_rows: u16) {}

    /// Offer a rebuilt row set tagged `key`; a live overlay (the fleet
    /// dashboard) replaces its rows and returns `true`. Push, not poll.
    fn refresh_items(&mut self, _key: &str, _items: &[SelectItem]) -> bool {
        false
    }
}

/// The sidebar's actionable rows: strip-relative row and what it commits.
pub(crate) type SidebarRows = Vec<(u16, phux_config::keybind::ResolvedAction)>;

/// Stacked overlay state: the top captures input; rendering walks the stack
/// bottom-up.
#[derive(Default)]
pub(crate) struct OverlayState {
    /// Bottom-to-top stack; the last element is the input target.
    stack: Vec<Box<dyn RenderOverlay>>,
    /// The attach's `[chrome]` breakpoints, stamped onto every pushed overlay.
    breakpoints: ChromeBreakpoints,
    /// The last press that entered copy-mode, outliving the overlay so a
    /// repeat press counts as a double- or triple-click.
    last_click: Option<copy_mode::ClickRecord>,
}

impl std::fmt::Debug for OverlayState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OverlayState")
            .field("depth", &self.stack.len())
            .field("breakpoints", &self.breakpoints)
            .field("last_click", &self.last_click)
            .finish()
    }
}

/// `overlay` as the concrete type `T`, for the hooks only one overlay has.
fn cast<T: RenderOverlay>(overlay: &dyn RenderOverlay) -> Option<&T> {
    (overlay as &dyn std::any::Any).downcast_ref()
}

impl OverlayState {
    /// The top overlay, when it is a `T`.
    fn top<T: RenderOverlay>(&self) -> Option<&T> {
        cast(self.stack.last()?.as_ref())
    }

    /// The top overlay, mutably, when it is a `T`.
    fn top_mut<T: RenderOverlay>(&mut self) -> Option<&mut T> {
        (self.stack.last_mut()?.as_mut() as &mut dyn std::any::Any).downcast_mut()
    }

    /// Count a copy-mode press on `pane`'s `(col, row)` at `now`: 1 for a
    /// single click, 2 for a double, 3 for a triple.
    pub(crate) fn count_click(
        &mut self,
        pane: &phux_protocol::ResourceId,
        col: u16,
        row: u16,
        now: std::time::Instant,
    ) -> u8 {
        copy_mode::ClickRecord::press(&mut self.last_click, pane, col, row, now)
    }

    /// Empty state — no overlay active, shipped breakpoints.
    #[must_use]
    pub(crate) const fn new() -> Self {
        Self {
            stack: Vec::new(),
            breakpoints: ChromeBreakpoints::DEFAULT,
            last_click: None,
        }
    }

    /// Adopt the attach's `[chrome]` breakpoints, re-stamping stacked
    /// overlays so a reload reaches an open modal.
    pub(crate) fn set_breakpoints(&mut self, bp: ChromeBreakpoints) {
        self.breakpoints = bp;
        for overlay in &mut self.stack {
            overlay.set_breakpoints(bp);
        }
    }

    /// Re-stamp every stacked overlay with a reloaded [`Theme`]; see
    /// [`RenderOverlay::set_theme`].
    pub(crate) fn set_theme(&mut self, theme: &Theme) {
        for overlay in &mut self.stack {
            overlay.set_theme(theme);
        }
    }

    /// The panes to number over the view, in their numbers' order
    /// (`display-panes`); `None` draws no numbers.
    #[must_use]
    pub(crate) fn pane_numbers(&self) -> Option<&[phux_protocol::ResourceId]> {
        Some(self.top::<PaneNumbers>()?.panes())
    }

    /// Hand the top [`SidebarCursor`] the sidebar's actionable rows and
    /// return the row to light (`focus-sidebar`).
    pub(crate) fn sidebar_rows(&mut self, rows: &dyn Fn() -> SidebarRows) -> Option<u16> {
        self.top_mut::<SidebarCursor>()?.sidebar_rows(rows)
    }

    /// `true` when at least one overlay is active.
    #[must_use]
    pub(crate) const fn is_active(&self) -> bool {
        !self.stack.is_empty()
    }

    /// The copy-mode selection (pane-local cells), when copy-mode is on top:
    /// a highlight over the live pane, which the driver repaints inverted.
    #[must_use]
    pub(crate) fn copy_selection(&self) -> Option<SelectionRect> {
        Some(self.top::<CopyModeOverlay>()?.copy_selection())
    }

    /// Number of overlays currently stacked (0 when inactive).
    #[must_use]
    pub(crate) fn depth(&self) -> usize {
        self.stack.len()
    }

    /// `true` when the top overlay is input-passthrough (which-key).
    #[must_use]
    pub(crate) fn top_is_passthrough(&self) -> bool {
        self.stack.last().is_some_and(|o| o.is_input_passthrough())
    }

    /// Whether Escape cancels the pending prefix: which-key is on top.
    #[must_use]
    pub(crate) fn passthrough_escape_cancels_prefix(&self) -> bool {
        self.top::<WhichKeyOverlay>().is_some()
    }

    /// `true` while a context menu is up: it hover-tracks the pointer with no
    /// button held, so the driver raises any-motion reporting (`?1003h`).
    #[must_use]
    pub(crate) fn wants_pointer_hover(&self) -> bool {
        self.stack
            .iter()
            .any(|o| cast::<ContextMenu>(o.as_ref()).is_some())
    }

    /// Hand every surviving overlay the focused pane's new size; runs after
    /// [`Self::dismiss_stale_on_resize`].
    pub(crate) fn on_viewport_resize(&mut self, pane_cols: u16, pane_rows: u16) {
        for overlay in &mut self.stack {
            overlay.on_viewport_resize(pane_cols, pane_rows);
        }
    }

    /// Push `overlay` on top, stamped with the attach's breakpoints.
    pub(crate) fn push(&mut self, mut overlay: Box<dyn RenderOverlay>) {
        overlay.set_breakpoints(self.breakpoints);
        self.stack.push(overlay);
    }

    /// The request id the top overlay is a placeholder for, if any.
    #[must_use]
    pub(crate) fn top_pending_request(&self) -> Option<u32> {
        self.top::<ToastOverlay>()?.pending_request()
    }

    /// The top path picker's `(root, query)`; never a hidden one's.
    #[must_use]
    pub(crate) fn path_search(&self) -> Option<(&str, &str)> {
        Some(self.top::<PathPicker>()?.path_search())
    }

    /// Refresh only the active path picker; a covered or dismissed one stays inert.
    pub(crate) fn update_paths(
        &mut self,
        result: &phux_protocol::wire::frame::PathQueryResult,
    ) -> bool {
        self.top_mut::<PathPicker>()
            .is_some_and(|top| top.update_paths(result))
    }

    /// `true` while some stacked placeholder awaits `request_id`.
    #[must_use]
    pub(crate) fn awaits(&self, request_id: u32) -> bool {
        self.stack.iter().any(|overlay| {
            cast::<ToastOverlay>(overlay.as_ref())
                .is_some_and(|toast| toast.pending_request() == Some(request_id))
        })
    }

    /// Replace the top overlay only when it is the placeholder for
    /// `request_id`: a reply for a dismissed or covered placeholder opens
    /// nothing (it would steal the user's next keystroke).
    pub(crate) fn replace_pending(
        &mut self,
        request_id: u32,
        overlay: Box<dyn RenderOverlay>,
    ) -> bool {
        if self.top_pending_request() != Some(request_id) {
            return false;
        }
        self.stack.pop();
        self.push(overlay);
        true
    }

    /// Pop the top overlay (no-op when empty).
    pub(crate) fn dismiss(&mut self) {
        self.stack.pop();
    }

    /// Pop the top overlay when it is a passthrough notice (a job's
    /// "running" toast), so the job's result replaces it rather than
    /// stacking on it. The which-key panel is passthrough too but stays: it
    /// belongs to the pending prefix, not to the job.
    pub(crate) fn dismiss_passthrough_notice(&mut self) {
        if self.top_is_passthrough() && !self.passthrough_escape_cancels_prefix() {
            self.stack.pop();
        }
    }

    /// Dispatch a key to the top overlay (see `settle`).
    pub(crate) fn handle_key(&mut self, key: &KeyEvent) -> OverlayOutcome {
        let Some(top) = self.stack.last_mut() else {
            return OverlayOutcome::None;
        };
        let command = top.handle_key(key);
        self.settle(command)
    }

    /// Turn the top overlay's command into the dispatcher's outcome, popping
    /// it on `Dismiss`, `Commit`, and `Copy` (tmux-style copy-and-exit).
    fn settle(&mut self, command: OverlayCommand) -> OverlayOutcome {
        match command {
            OverlayCommand::Stay => OverlayOutcome::None,
            OverlayCommand::Dismiss => {
                self.dismiss();
                OverlayOutcome::None
            }
            OverlayCommand::Commit(action) => {
                self.dismiss();
                OverlayOutcome::RunAction(action)
            }
            OverlayCommand::RunAbove(action) => OverlayOutcome::RunAction(action),
            OverlayCommand::Copy(req) => {
                self.dismiss();
                OverlayOutcome::Copy(req)
            }
            OverlayCommand::CopyAndStay(req) => OverlayOutcome::Copy(req),
            OverlayCommand::ScrollViewport(delta) => OverlayOutcome::ScrollViewport(delta),
            OverlayCommand::ReloadConfig => OverlayOutcome::ReloadConfig,
            OverlayCommand::Search(req) => OverlayOutcome::Search(req),
            OverlayCommand::Motion(req) => OverlayOutcome::Motion(req),
            OverlayCommand::Paste(paste) => {
                self.dismiss();
                OverlayOutcome::Paste(paste)
            }
            OverlayCommand::SetClipboard(text) => {
                self.dismiss();
                OverlayOutcome::SetClipboard(text)
            }
        }
    }

    /// Hand copy-mode the pane's visible rows to resolve its
    /// [`OverlayCommand::Motion`] against.
    pub(crate) fn apply_copy_motion(&mut self, motion: CopyMotion, rows: &[Vec<u32>]) {
        if let Some(top) = self.top_mut::<CopyModeOverlay>() {
            top.apply_copy_motion(motion, rows);
        }
    }

    /// Tell copy-mode the full-screen row now on its pane's viewport row 0,
    /// so a selection's anchor stays on its cell across scrolls.
    pub(crate) fn set_copy_viewport_top(&mut self, screen_top: u32) {
        if let Some(top) = self.top_mut::<CopyModeOverlay>() {
            top.set_copy_viewport_top(screen_top);
        }
    }

    /// Hand copy-mode the result of its [`OverlayCommand::Search`].
    pub(crate) fn apply_copy_search(&mut self, result: CopySearchResult) {
        if let Some(top) = self.top_mut::<CopyModeOverlay>() {
            top.apply_search_result(result);
        }
    }

    /// Hand copy-mode a search it did not start ([`CopyModeOverlay::adopt_search`]).
    pub(crate) fn adopt_copy_search(&mut self, needle: String, result: CopySearchResult) {
        if let Some(top) = self.top_mut::<CopyModeOverlay>() {
            top.adopt_search(needle, result);
        }
    }

    /// Copy-mode's search hits to mark on the pane, if it is searching.
    #[must_use]
    pub(crate) fn copy_search_view(&self) -> Option<CopySearchView<'_>> {
        self.top::<CopyModeOverlay>()?.search_view()
    }

    /// Copy-mode's search text for the status strip.
    #[must_use]
    pub(crate) fn copy_search_status(&self) -> Option<String> {
        self.top::<CopyModeOverlay>()?.search_status()
    }

    /// Insert a paste into the top overlay, control characters removed so a
    /// pasted Enter or Escape never becomes a command.
    pub(crate) fn handle_paste(&mut self, text: &str) {
        if let Some(top) = self.stack.last_mut() {
            let text: String = text.chars().filter(|ch| !ch.is_control()).collect();
            top.handle_paste(&text);
        }
    }

    /// Hand a rebuilt row set to the stack top-down; `true` when a live
    /// overlay accepted it.
    pub(crate) fn refresh_items(&mut self, key: &str, items: &[SelectItem]) -> bool {
        self.stack
            .iter_mut()
            .rev()
            .any(|overlay| overlay.refresh_items(key, items))
    }

    /// Dispatch a mouse event to the top overlay (see `settle`).
    pub(crate) fn handle_mouse(&mut self, mouse: &MouseEvent) -> OverlayOutcome {
        let Some(top) = self.stack.last_mut() else {
            return OverlayOutcome::None;
        };
        let command = top.handle_mouse(mouse);
        self.settle(command)
    }

    /// The union of the stacked overlays' bounds, centered inside `content`
    /// (the pane content rect, so a modal never covers the sidebar), or
    /// `None` when any overlay is full-screen (the driver then clears and
    /// paints the whole viewport).
    #[must_use]
    pub(crate) fn active_bounds(&self, content: Rect) -> Option<Rect> {
        if self.stack.is_empty() {
            return None;
        }
        let mut union: Option<Rect> = None;
        for overlay in &self.stack {
            // Any full-screen overlay forces the whole-viewport path.
            let b = overlay.bounds(content)?;
            union = Some(union.map_or(b, |u| u.union(b)));
        }
        union
    }

    /// Paint the stack bottom-up into a full-viewport buffer and emit it.
    /// Not a diff: callers clear the screen first.
    pub(crate) fn paint(&self, out: &mut impl Write, viewport_dims: (u16, u16)) -> io::Result<()> {
        if self.stack.is_empty() {
            return Ok(());
        }
        let area = Rect::new(0, 0, viewport_dims.0, viewport_dims.1);
        let mut buf = Buffer::empty(area);
        for overlay in &self.stack {
            overlay.render(area, &mut buf);
        }
        emit_buffer(out, &buf)
    }

    /// Paint the stack against `content` but emit only the cells inside
    /// `clip` plus a one-cell `shadow` below and right (`Color::Reset`
    /// disables it): the floating-modal path over already-painted panes.
    pub(crate) fn paint_clipped(
        &self,
        out: &mut impl Write,
        viewport_dims: (u16, u16),
        content: Rect,
        clip: Rect,
        shadow: Color,
    ) -> io::Result<()> {
        if self.stack.is_empty() {
            return Ok(());
        }
        let area = Rect::new(0, 0, viewport_dims.0, viewport_dims.1);
        let mut buf = Buffer::empty(area);
        for overlay in &self.stack {
            overlay.render(content, &mut buf);
        }
        emit_buffer_clipped(out, &mut buf, clip.intersection(area), shadow)
    }
}

/// A pointer position as a viewport cell: negative or NaN is 0, beyond
/// `u16::MAX` saturates (a malformed report never breaks routing).
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "clamped to 0..=u16::MAX first"
)]
pub(crate) fn pointer_cell(p: f64) -> u16 {
    p.max(0.0).min(f64::from(u16::MAX)) as u16
}

#[cfg(test)]
mod tests;
