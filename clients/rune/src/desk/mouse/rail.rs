//! The history rail's thumb: where it sits, the part of a row a trackpad
//! or a wheel's travel has drawn included, and the pointer that grabs it.
//!
//! Grabbed, the thumb follows the pointer and the view scrolls to the row
//! under it, whole rows only: scrubbing drops any part of a row and any
//! wheel travel under way. A press on the track beside the thumb pages
//! toward the pointer, as a Mac's scroller does.

use phux_client_runtime::engine::Scroll;
use phux_client_runtime::publication::Scrollbar;
use phux_protocol::ids::ResourceId;

use super::super::Desk;
use crate::num;

/// Where a history thumb sits on its track, in points from the top.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Thumb {
    /// Its length.
    pub(crate) len: f32,
    /// Its top.
    pub(crate) top: f32,
    /// Rows its top's travel spans, top of history to the live tail.
    rows: f32,
    /// Points its top travels.
    span: f32,
}

impl Thumb {
    /// The thumb for `bar` on a `track` points tall, at least `least` long,
    /// with `glide` of a row drawn past the view's first row.
    pub(crate) fn of(bar: Scrollbar, glide: f32, track: f32, least: f32) -> Self {
        let len = (bar.len as f32 / bar.total.max(1) as f32 * track).clamp(least.min(track), track);
        // Not at the tail, so there is history above or below to travel.
        let rows = bar.total.saturating_sub(bar.len).max(1) as f32;
        let span = track - len;
        let top = ((bar.offset as f32 + glide) / rows * span).clamp(0.0, span);
        Self {
            len,
            top,
            rows,
            span,
        }
    }

    /// The history row a thumb whose top is at `top` shows first.
    fn row_at(self, top: f32) -> u64 {
        if self.span <= 0.0 {
            return 0;
        }
        num::sat_u64((top.clamp(0.0, self.span) / self.span * self.rows).round())
    }
}

/// What a press on the rail took hold of, kept in the drag's scratch.
const PAGED: f32 = f32::NAN;

impl Desk {
    /// `terminal`'s history thumb on its pane's track, while it is scrolled
    /// back.
    pub(crate) fn rail_thumb(&self, terminal: &ResourceId, least: f32) -> Option<Thumb> {
        let client = self.connection.client.as_ref()?;
        let frame = client.acquire_view(self.view_of(terminal)?)?;
        let track = self.pane_area(terminal)?[1];
        let bar = frame.scrollbar;
        (!bar.at_tail() && bar.total > 0)
            .then(|| Thumb::of(bar, self.glide(terminal), track, least))
    }

    /// The pointer came onto `terminal`'s rail, or left it.
    pub(crate) fn hover_rail(&mut self, terminal: &ResourceId, inside: bool) {
        if inside {
            self.connection.pointer.rail = Some(terminal.clone());
        } else if self.connection.pointer.rail.as_ref() == Some(terminal) {
            self.connection.pointer.rail = None;
        }
    }

    /// Whether `terminal`'s rail is under the pointer or in its hand.
    pub(crate) fn rail_hovered(&self, terminal: &ResourceId) -> bool {
        self.connection.pointer.rail.as_ref() == Some(terminal)
    }

    /// A press, drag or release on `terminal`'s rail at `drag.y` along its
    /// track: the thumb's grab, or a page toward a press beside it.
    pub(crate) fn rail_drag(&mut self, terminal: &ResourceId, drag: &mut rune::Drag, least: f32) {
        let Some(thumb) = self.rail_thumb(terminal, least) else {
            return;
        };
        if drag.phase == rune::Phase::Down {
            self.stop_ease();
            let on_thumb = (thumb.top..=thumb.top + thumb.len).contains(&drag.y);
            if on_thumb {
                drag.data = drag.y - thumb.top;
            } else {
                drag.data = PAGED;
                self.rail_page(terminal, drag.y < thumb.top);
            }
            return;
        }
        if drag.data.is_nan() || drag.cancelled() {
            return;
        }
        let row = thumb.row_at(drag.y - drag.data);
        self.scrub_to(terminal, row);
    }

    /// A page of `terminal`'s history, older when `up`.
    fn rail_page(&mut self, terminal: &ResourceId, up: bool) {
        let (Some(client), Some(view)) = (self.connection.client.clone(), self.view_of(terminal))
        else {
            return;
        };
        let rows = client
            .acquire_view(view)
            .map_or(1, |frame| i64::from(frame.rows.saturating_sub(1).max(1)));
        let rows = if up { -rows } else { rows };
        let _ = client.with_control(|control| control.scroll_view(view, Scroll::Delta(rows)));
        self.generation += 1;
    }

    /// Scroll `terminal`'s view to show history row `row` first, whole.
    fn scrub_to(&mut self, terminal: &ResourceId, row: u64) {
        let (Some(client), Some(view)) = (self.connection.client.clone(), self.view_of(terminal))
        else {
            return;
        };
        self.forget_glide();
        let Some(at) = self.history_offset(terminal) else {
            return;
        };
        let delta = num::sat_i64(row as f64 - at as f64);
        if delta != 0 {
            let _ = client.with_control(|control| control.scroll_view(view, Scroll::Delta(delta)));
        }
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bar(offset: u64) -> Scrollbar {
        Scrollbar {
            total: 224,
            offset,
            len: 24,
        }
    }

    #[test]
    fn a_glide_moves_the_thumb_by_its_part_of_a_row() {
        let whole = Thumb::of(bar(100), 0.0, 400.0, 24.0);
        let half = Thumb::of(bar(100), 0.5, 400.0, 24.0);
        let row = Thumb::of(bar(101), 0.0, 400.0, 24.0);
        assert!(((half.top - whole.top) - (row.top - whole.top) / 2.0).abs() < 1e-4);
        assert!(row.top > whole.top, "toward the tail moves it down");
    }

    #[test]
    fn the_thumb_maps_back_to_the_row_it_shows() {
        let thumb = Thumb::of(bar(0), 0.0, 400.0, 24.0);
        assert_eq!(thumb.row_at(0.0), 0);
        assert_eq!(thumb.row_at(-50.0), 0, "past the top is the top");
        assert_eq!(thumb.row_at(thumb.span), 200);
        assert_eq!(thumb.row_at(thumb.span / 2.0), 100);
    }
}
