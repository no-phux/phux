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
//! It belongs to the history row it was set at: anything else that moves
//! the view (keys, find, copy mode, typing at the tail) leaves it behind.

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
    /// [`Place::scrolled`] when the leftover was left. A view another path
    /// moved shows no part of a row, and the next event starts afresh.
    at: Option<i64>,
}

/// Where a view is in its history.
#[derive(Debug, Clone, Copy)]
pub(super) struct Place {
    pub(super) at_tail: bool,
    /// The rows anything has scrolled it, net, toward newer rows. The
    /// offset alone cannot tell: older history that loads above the view
    /// moves it too.
    pub(super) scrolled: i64,
}

impl Desk {
    /// Whole rows for `dy` points over `terminal`, positive revealing
    /// older rows. With `glide`, a part of a row sends the whole row.
    pub(super) fn wheel_steps(&mut self, terminal: &ResourceId, dy: f32, glide: bool) -> i64 {
        let cell_h = self.metrics().cell_h;
        let at_tail = !self.has_fringe(terminal);
        let at = self.place(terminal).map(|place| place.scrolled);
        let wheel = &mut self.connection.pointer.wheel;
        // Leftover fractions belong to the pane, the way they came and,
        // for a glide, the history row they were left at.
        let moved = glide && wheel.at != at;
        if wheel.pane.as_ref() != Some(terminal) || wheel.glide != glide || moved {
            *wheel = Wheel {
                pane: Some(terminal.clone()),
                rows: 0.0,
                glide,
                at,
            };
        }
        // Nothing is below the live tail to draw a part of a row over.
        if glide && at_tail {
            wheel.rows = 0.0;
        }
        wheel.rows += dy / cell_h;
        // Parts of a row that add up to whole rows (a wheel's eased travel,
        // fed a share a frame) land whole, not a hair past a row.
        if glide && (wheel.rows - wheel.rows.round()).abs() < 1e-4 {
            wheel.rows = wheel.rows.round();
        }
        let rows = if glide {
            wheel.rows.ceil()
        } else {
            wheel.rows.trunc()
        };
        wheel.rows -= rows;
        num::sat_i64(rows).clamp(-MAX_WHEEL_STEPS, MAX_WHEEL_STEPS)
    }

    /// History was asked for `steps` rows from `before`: the leftover now
    /// belongs to where it landed. Stopped short (history's top, or the live
    /// tail), the part of a row sent ahead has nowhere to go; and with no
    /// view to say where, neither has it. The rows it stopped short by.
    pub(super) fn glide_landed(
        &mut self,
        terminal: &ResourceId,
        steps: i64,
        before: Option<Place>,
    ) -> f32 {
        let after = self.place(terminal);
        let wheel = &mut self.connection.pointer.wheel;
        wheel.at = after.map(|place| place.scrolled);
        let wanted = steps.unsigned_abs();
        let moved = before.zip(after).map_or(0, |(before, after)| {
            before.scrolled.abs_diff(after.scrolled).min(wanted)
        });
        if moved == wanted {
            return 0.0;
        }
        let ahead = std::mem::take(&mut wheel.rows);
        (wanted - moved) as f32 + if steps > 0 { ahead } else { 0.0 }
    }

    /// How much of a row `terminal`'s history shows past its first, in
    /// `[0, 1)`: what a trackpad scrolled toward the live tail that the
    /// view is a row behind. Zero unless the row below shows it, and once
    /// anything else has moved the view off the row it was left at.
    pub(crate) fn glide(&self, terminal: &ResourceId) -> f32 {
        let wheel = &self.connection.pointer.wheel;
        let ours = wheel.glide && wheel.pane.as_ref() == Some(terminal);
        let here =
            wheel.at.is_some() && wheel.at == self.place(terminal).map(|place| place.scrolled);
        if ours && here && self.has_fringe(terminal) {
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

    #[cfg(test)]
    pub(crate) fn history_offset(&self, terminal: &ResourceId) -> Option<u64> {
        let client = self.connection.client.as_ref()?;
        let frame = client.acquire_view(self.view_of(terminal)?)?;
        Some(frame.scrollbar.offset)
    }

    pub(super) fn place(&self, terminal: &ResourceId) -> Option<Place> {
        let client = self.connection.client.as_ref()?;
        let frame = client.acquire_view(self.view_of(terminal)?)?;
        Some(Place {
            at_tail: frame.scrollbar.at_tail(),
            scrolled: frame.scrolled,
        })
    }
}
