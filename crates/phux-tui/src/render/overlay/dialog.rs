//! Shared lifecycle and layout for dialog overlays. The caller owns the
//! contents and input policy.

use std::cell::Cell;
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratcn::Dialog;
use ratcn::runtime::{DeclareCtx, Event, EventResult, FocusState, Ratcn};

use super::widgets::{centered, centered_panel};
use crate::render::kit::{self, Surface};
use crate::render::{ChromeBreakpoints, Theme};

/// How long a new prompt ignores what allows, so a word being typed or an
/// Enter already on its way can't answer a question the person never saw.
const PROMPT_ARMING: Duration = Duration::from_millis(500);

/// When a prompt that nobody asked for came up. Allowing, by key or by click,
/// waits out [`PROMPT_ARMING`]; denying does not.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Shown(Instant);

impl Shown {
    pub(crate) fn now() -> Self {
        Self(Instant::now())
    }

    pub(crate) fn can_allow(self) -> bool {
        self.0.elapsed() >= PROMPT_ARMING
    }

    /// The same prompt after the pause.
    #[cfg(test)]
    pub(crate) fn armed(self) -> Self {
        Self(self.0.checked_sub(PROMPT_ARMING).unwrap_or(self.0))
    }
}

#[derive(Debug)]
pub(crate) struct DialogSurface<S, M> {
    pub(crate) theme: Theme,
    pub(crate) breakpoints: ChromeBreakpoints,
    /// The last viewport, used to lay out the dialog for input.
    viewport: Cell<Rect>,
    surface: Surface<S, M>,
}

impl<S: 'static, M: 'static> DialogSurface<S, M> {
    pub(crate) fn new(
        theme: &Theme,
        focus: impl Fn(&S) -> &FocusState + 'static,
        on_focus: impl Fn(FocusState) -> M + 'static,
    ) -> Self {
        Self {
            theme: *theme,
            breakpoints: ChromeBreakpoints::default(),
            viewport: Cell::new(Rect::new(0, 0, 80, 24)),
            surface: Surface::new(Ratcn::new().focus(focus, on_focus)),
        }
    }

    pub(crate) const fn viewport(&self) -> Rect {
        self.viewport.get()
    }

    pub(crate) fn paint(
        &self,
        viewport: Rect,
        buf: &mut Buffer,
        modal: Rect,
        state: &S,
        declare: impl FnMut(&mut DeclareCtx<'_, S, M>),
    ) {
        self.viewport.set(viewport);
        self.surface
            .paint(buf, modal, state, &kit::theme(&self.theme), declare);
    }

    pub(crate) fn route(
        &mut self,
        event: Event,
        state: &S,
        declare: impl FnMut(&mut DeclareCtx<'_, S, M>),
    ) -> EventResult<M> {
        self.surface
            .route(event, state, &kit::theme(&self.theme), declare)
    }

    pub(crate) fn invalidate(&self) {
        self.surface.invalidate();
    }
}

/// Implements only the rendering lifecycle on an existing `RenderOverlay`.
macro_rules! dialog_lifecycle {
    ($ui:ident, $state:ident, $area:ident, $declare:ident) => {
        fn render(&self, area: ratatui::layout::Rect, buf: &mut ratatui::buffer::Buffer) {
            let modal = self.$area(area);
            self.$ui
                .paint(area, buf, modal, &self.$state, self.$declare(modal));
        }

        fn bounds(&self, area: ratatui::layout::Rect) -> Option<ratatui::layout::Rect> {
            Some(self.$area(area))
        }

        fn set_breakpoints(&mut self, bp: $crate::render::ChromeBreakpoints) {
            self.$ui.breakpoints = bp;
            self.$ui.invalidate();
        }

        fn set_theme(&mut self, theme: &$crate::render::Theme) {
            self.$ui.theme = *theme;
        }

        fn on_viewport_resize(&mut self, _pane_cols: u16, _pane_rows: u16) {
            self.$ui.invalidate();
        }
    };
}

pub(crate) use dialog_lifecycle;

/// Start a ratcn dialog filling the rect already assigned to the overlay.
pub(crate) fn dialog<S: 'static, M: 'static>(title: impl Into<String>, area: Rect) -> Dialog<S, M> {
    Dialog::new()
        .title(title)
        .outer_width(area.width)
        .outer_height(area.height)
}

/// Border and padding above and below, the gap, and the one-row actions.
pub(crate) const CHROME_ROWS: u16 = 2 + 2 + 1 + 1;

pub(crate) fn dialog_width(outer: Rect, min_width: u16, bp: ChromeBreakpoints) -> u16 {
    centered_panel(outer, 5, min_width, 0, bp).width
}

pub(crate) fn fit_description(outer: Rect, width: u16, text: &str, chrome_rows: u16) -> Rect {
    let rows = ratcn::geometry::wrapped_height(text, width.saturating_sub(4));
    center_dialog(outer, width, rows.saturating_add(chrome_rows))
}

pub(super) fn center_dialog(outer: Rect, width: u16, height: u16) -> Rect {
    centered(outer, 0, width, height)
}

/// Fit a picker to its rows without shifting its query or shrinking on refresh.
pub(super) fn list_panel(
    outer: Rect,
    bp: ChromeBreakpoints,
    rows: usize,
    chrome_rows: u16,
    tallest: &Cell<u16>,
) -> Rect {
    let roomy = centered_panel(outer, 5, 30, 10, bp);
    if bp.is_row_starved(outer.height) {
        return roomy;
    }
    let rows = u16::try_from(rows.max(1)).unwrap_or(u16::MAX);
    let height = rows
        .saturating_add(chrome_rows)
        .max(tallest.get())
        .min(roomy.height);
    tallest.set(height);
    Rect::new(roomy.x, roomy.y, roomy.width, height)
}
