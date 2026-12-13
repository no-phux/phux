//! Find in all panes in the loop ([`crate::attach::find`]): open the hits
//! as a picker, and settle a chosen hit's landing once its pane has focus
//! and the match has loaded, opening copy mode on it.

use phux_client_core::history::HistoryLoadState;

use super::{SidebarReservation, StatusBarPainter};
use crate::attach::copy::{search_loaded, viewport_screen_top};
use crate::attach::find;
use crate::attach::input_dispatch::{focused_pane_rect_for, land_on_match};
use crate::attach::pane_state::published_terminal;
use crate::render::overlay::{CopyModeOverlay, SelectList};

impl super::SessionLoop {
    /// Land a waiting find on its pane, or keep waiting while the pane's
    /// history is still loading toward the match.
    pub(super) fn settle_find<W: crate::attach::RenderSink>(
        &mut self,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) {
        let Some(pending) = find::pending_for(self.mirror.focused_resource.as_ref()) else {
            return;
        };
        let waited = std::time::Instant::now() >= pending.until;
        let kernel = &mut self.mirror.engine_kernel;
        if published_terminal(kernel, &pending.pane).is_none() {
            if waited {
                find::clear();
            }
            return;
        }
        // ponytail: rescans the loaded history each loop turn while pages
        // arrive; bounded by the landing's wait.
        let matches = search_loaded(kernel, &pending.pane, &pending.needle);
        let loading = kernel
            .history_cache(&pending.pane)
            .is_some_and(|history| history.status().state == HistoryLoadState::Loading);
        if matches.len() <= pending.nth && loading && !waited {
            return;
        }
        find::clear();
        self.land(pending, matches, out, sidebar);
    }

    /// Open copy mode on the `nth` newest of `matches`, scrolled into view.
    fn land<W: crate::attach::RenderSink>(
        &mut self,
        pending: find::Pending,
        matches: Vec<crate::render::overlay::SearchMatch>,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) {
        let rect = focused_pane_rect_for(
            &self.mirror.geometry.project(&self.mirror.workspace),
            self.mirror.zoomed.as_ref(),
            Some(&pending.pane),
            self.viewport_dims,
            self.settings
                .status_bar
                .as_ref()
                .map(StatusBarPainter::position),
            sidebar,
        );
        let (row, col) = (self.mirror.panes.get(&pending.pane))
            .and_then(|slot| slot.renderer.last_cursor_local())
            .unwrap_or((0, 0));
        self.overlays
            .push(Box::new(CopyModeOverlay::new(row, col, rect.w, rect.h)));
        // Matches are oldest first; `nth` counts from the newest.
        let current = matches.len().saturating_sub(pending.nth + 1);
        let kernel = &mut self.mirror.engine_kernel;
        let result = land_on_match(
            kernel,
            &mut self.mirror.panes,
            &pending.pane,
            matches,
            current,
            rect.h,
        );
        if let Some(top) = published_terminal(kernel, &pending.pane).and_then(viewport_screen_top) {
            self.overlays.set_copy_viewport_top(top);
        }
        self.overlays.adopt_copy_search(pending.needle, result);
        self.paint_overlay(out, sidebar);
    }

    /// Open the picker a job found, in place of its running notice.
    pub(super) fn open_picker<W: crate::attach::RenderSink>(
        &mut self,
        picker: crate::attach::jobs::Picker,
        out: &mut W,
        sidebar: Option<SidebarReservation>,
    ) {
        self.overlays.dismiss_passthrough_notice();
        let list = SelectList::new(picker.title, picker.items, &self.settings.theme)
            .with_placeholder("Filter results");
        self.overlays.push(Box::new(list));
        self.paint_overlay(out, sidebar);
    }
}
