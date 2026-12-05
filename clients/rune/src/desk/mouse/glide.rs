//! Wheel deltas as rows, and trackpad scrolling through history that
//! follows the fingers point by point rather than a row at a time.
//!
//! A delta smaller than a row carries to the next. A notched wheel, a
//! program's wheel and the alternate screen's arrows send whole rows and
//! keep the rest. Through history, a trackpad's (precise) rows are sent
//! ahead instead: the view scrolls a whole row as soon as any part of one
//! is asked for, and draws the grid that part of a row short of it, over
//! the row below the viewport that the replica projects with a scrolled
//! back view (`grid::fringe`). The drawn shift lands with each event and
//! never animates; it goes when the rows land whole or at the live tail.

use phux_protocol::ids::ResourceId;

use super::super::Desk;
use super::MAX_WHEEL_STEPS;
use crate::num;

/// The wheel's leftover: rows asked for and not sent.
#[derive(Debug, Default)]
pub(crate) struct Wheel {
    /// The pane the leftover belongs to.
    pane: Option<ResourceId>,
    /// A fraction of a row either way, or with `glide` the part of a row
    /// sent ahead, in `(-1, 0]`.
    rows: f32,
    /// History scrolled by a trackpad: the leftover is drawn.
    glide: bool,
}

impl Desk {
    /// Whole rows for `dy` points over `terminal`, positive revealing
    /// older rows. With `glide`, a part of a row sends the whole row.
    pub(super) fn wheel_steps(&mut self, terminal: &ResourceId, dy: f32, glide: bool) -> i64 {
        let cell_h = self.metrics().cell_h;
        let at_tail = !self.has_fringe(terminal);
        let wheel = &mut self.connection.wheel;
        // Leftover fractions belong to the pane and the way they came.
        if wheel.pane.as_ref() != Some(terminal) || wheel.glide != glide {
            *wheel = Wheel {
                pane: Some(terminal.clone()),
                rows: 0.0,
                glide,
            };
        }
        // Nothing is below the live tail to draw a part of a row over.
        if glide && at_tail {
            wheel.rows = 0.0;
        }
        wheel.rows += dy / cell_h;
        let rows = if glide {
            wheel.rows.ceil()
        } else {
            wheel.rows.trunc()
        };
        wheel.rows -= rows;
        num::sat_i64(rows).clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS)
    }

    /// History stopped short of `wanted` rows (its top, or the live tail):
    /// the part of a row sent ahead has nowhere to go.
    pub(super) const fn glide_stopped(&mut self, wanted: u64, moved: u64) {
        if moved != wanted {
            self.connection.wheel.rows = 0.0;
        }
    }

    /// How much of a row `terminal`'s history shows past its first, in
    /// `[0, 1)`: what a trackpad scrolled toward the live tail that the
    /// view is a row behind. Zero unless the row below shows it.
    pub(crate) fn glide(&self, terminal: &ResourceId) -> f32 {
        let wheel = &self.connection.wheel;
        let ours = wheel.glide && wheel.pane.as_ref() == Some(terminal);
        if ours && self.has_fringe(terminal) {
            -wheel.rows
        } else {
            0.0
        }
    }

    /// The glide in points: how far up `terminal`'s grid is drawn, and so
    /// how far below a point on the pane its cell lies.
    pub(crate) fn glide_points(&self, terminal: &ResourceId) -> f32 {
        self.glide(terminal) * self.metrics().cell_h
    }

    /// Whether `terminal`'s view carries the row below its viewport.
    fn has_fringe(&self, terminal: &ResourceId) -> bool {
        self.connection
            .client
            .as_ref()
            .zip(self.view_of(terminal))
            .and_then(|(client, view)| client.acquire_view(view))
            .is_some_and(|frame| !frame.buffer.fringe.is_empty())
    }

    /// The first history row `terminal`'s viewport shows.
    pub(super) fn history_offset(&self, terminal: &ResourceId) -> Option<u64> {
        let client = self.connection.client.as_ref()?;
        let frame = client.acquire_view(self.view_of(terminal)?)?;
        Some(frame.scrollbar.offset)
    }
}
