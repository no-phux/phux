//! A mouse wheel's notches and the page keys, eased through history.
//!
//! A trackpad's rows already follow the fingers point by point
//! (`mouse::glide`). A notched wheel asks for three rows at a time and the
//! page keys for a page, and landing each in one frame made history jump.
//! Through history, with smooth scrolling on, what they ask for is added
//! to a distance still to travel, and each poll feeds the frame's share of
//! it, along the wheel's spring (`ui::motion::wheel`), through the same
//! glide a trackpad's deltas take: the grid draws the part of a row over
//! the row below the viewport, so the content moves by points, not rows.
//! Another notch retargets the travel with its speed kept. It lands in
//! about 130 ms, and never passes where it stops.
//!
//! The travel stops at history's top and at the live tail, when a trackpad
//! takes over, and when anything else moves the view (typing at the tail,
//! find, a key). Under Reduce Motion the spring lands at once, and with
//! the setting off the rows land whole, as they did.

use std::cell::Cell;
use std::time::Duration;

use phux_client_runtime::engine::{MouseMode, Scroll};
use phux_protocol::ids::ResourceId;
use rune::{Mods, Tx};

use super::super::Desk;
use crate::num;

/// A frame at 120 Hz: how soon the next share is fed.
const FRAME: f64 = 1.0 / 120.0;

/// Closer than this, in rows, and slower than [`REST_SPEED`], the travel
/// lands what is left.
const REST: f32 = 0.02;
const REST_SPEED: f32 = 1.0;

/// The most a travel's pull changes the rows' speed, in pt/s²: 9 pt from
/// one 120 Hz frame to the next, under the motion gate's jerk bound.
const PULL: f32 = 9.0 * 120.0 * 120.0;

/// Rows still to travel through one pane's history.
#[derive(Debug, Default)]
pub(crate) struct Ease {
    /// The pane travelling, while it does.
    pane: Option<ResourceId>,
    /// Rows still to go, positive toward older rows.
    left: f32,
    /// How fast `left` changes, rows a second, as the spring has it.
    speed: f32,
    /// When the last share was fed, on the app clock.
    at: f64,
    /// The history row the travel left the view at. A view another path
    /// moved ends the travel.
    offset: Option<u64>,
    /// The spring the view last asked for; `None` before a view, or with
    /// motion reduced, lands at once.
    spring: Cell<Option<rune::Spring>>,
    /// That spring slowed for this travel's distance
    /// (`ui::motion::wheel_travel`): slowed further as notches add to it,
    /// never quickened mid-flight.
    travel: Option<rune::Spring>,
}

impl Ease {
    /// Stop travelling, keeping the spring.
    fn stop(&mut self) {
        let spring = self.spring.take();
        *self = Self::default();
        self.spring.set(spring);
    }
}

impl Desk {
    /// The spring a view build asks the wheel's travel to move on.
    pub(crate) fn ease_on(&self, spring: Option<rune::Spring>) {
        self.connection.pointer.ease.spring.set(spring);
    }

    /// Whether `terminal`'s rows are eased through its history now: smooth
    /// scrolling on, and a spring that moves.
    const fn eases(&self) -> bool {
        self.settings.smooth_scroll && self.connection.pointer.ease.spring.get().is_some()
    }

    /// Ease `rows` more through `terminal`'s history, positive older.
    /// False when the rows should land whole instead.
    pub(super) fn ease_by(&mut self, terminal: &ResourceId, rows: f32) -> bool {
        if !self.eases() {
            return false;
        }
        let offset = self.history_offset(terminal);
        let cell_h = self.metrics().cell_h;
        let ease = &mut self.connection.pointer.ease;
        if ease.pane.as_ref() != Some(terminal) || ease.offset != offset {
            ease.stop();
            ease.pane = Some(terminal.clone());
            ease.offset = offset;
        }
        if ease.left == 0.0 {
            ease.at = self.clock;
        }
        ease.left += rows;
        let spring = ease.spring.get();
        let fits = spring.map(|s| crate::ui::motion::wheel_travel(s, ease.left * cell_h, PULL));
        ease.travel = match (ease.travel, fits) {
            (Some(now), Some(fits)) if now.duration >= fits.duration => Some(now),
            _ => fits,
        };
        true
    }

    /// A trackpad took over: the wheel's travel ends where it is.
    pub(super) fn stop_ease(&mut self) {
        self.connection.pointer.ease.stop();
    }

    /// Whether a wheel's or a page key's rows are still travelling.
    pub(crate) const fn easing(&self) -> bool {
        self.connection.pointer.ease.pane.is_some()
    }

    /// Keep polling while rows are left to travel.
    pub(crate) fn wake_ease(&self, tx: &mut Tx) {
        if self.easing() {
            tx.wake_after(Duration::from_secs_f64(FRAME));
        }
    }

    /// Feed this frame's share of the wheel's travel. True when the view
    /// moved.
    pub(crate) fn tick_wheel(&mut self, tx: &mut Tx) -> bool {
        let Some(terminal) = self.connection.pointer.ease.pane.clone() else {
            return false;
        };
        if self.history_offset(&terminal) != self.connection.pointer.ease.offset {
            self.stop_ease();
            return false;
        }
        let rows = self.share();
        let going = self.glide_rows(&terminal, rows);
        if rows != 0.0 {
            // The rail and the pill come and go on their own fades, as
            // they do under a person's wheel.
            tx.animated();
        }
        if going && self.connection.pointer.ease.left != 0.0 {
            self.connection.pointer.ease.offset = self.history_offset(&terminal);
            self.wake_ease(tx);
        } else {
            self.stop_ease();
        }
        rows != 0.0
    }

    /// The rows this frame travels, along the spring since the last.
    fn share(&mut self) -> f32 {
        let clock = self.clock;
        let ease = &mut self.connection.pointer.ease;
        let dt = num::narrow((clock - ease.at).clamp(0.0, 0.1));
        ease.at = clock;
        let Some(spring) = ease.travel.filter(|_| ease.spring.get().is_some()) else {
            return std::mem::take(&mut ease.left);
        };
        let (left, speed) = spring.sample(ease.left, ease.speed, 0.0, dt);
        if left.abs() < REST && speed.abs() < REST_SPEED {
            ease.speed = 0.0;
            return std::mem::take(&mut ease.left);
        }
        let rows = ease.left - left;
        ease.left = left;
        ease.speed = speed;
        rows
    }

    /// Scroll `terminal`'s history `rows`, positive older, by the glide a
    /// trackpad's take. False once it can go no further that way.
    pub(super) fn glide_rows(&mut self, terminal: &ResourceId, rows: f32) -> bool {
        let (Some(client), Some(view)) = (self.connection.client.clone(), self.view_of(terminal))
        else {
            return false;
        };
        let at_tail = client
            .acquire_view(view)
            .is_none_or(|frame| frame.scrollbar.at_tail());
        if at_tail && rows < 0.0 {
            return false;
        }
        let steps = self.wheel_steps(terminal, rows * self.metrics().cell_h, true);
        if steps == 0 {
            self.generation += 1;
            return true;
        }
        let before = self.history_offset(terminal);
        let _ = client.with_control(|control| control.scroll_view(view, Scroll::Delta(-steps)));
        let moved = before.zip(self.history_offset(terminal));
        self.glide_landed(steps.unsigned_abs(), moved);
        self.generation += 1;
        moved.is_some_and(|(before, after)| before.abs_diff(after) == steps.unsigned_abs())
    }

    /// A mouse wheel's notch over `terminal` at `at` in its grid's points:
    /// `dy` points eased through history (positive older), else as
    /// [`Self::wheel_by`] sends a wheel's whole rows (to a program that
    /// tracks the mouse, as arrows to a full-screen one).
    pub fn wheel_notch(&mut self, terminal: &ResourceId, at: (f32, f32), dy: f32, mods: Mods) {
        let reported = self.mouse_mode(terminal) != MouseMode::None && !mods.shift;
        let alt = self
            .connection
            .client
            .as_ref()
            .is_none_or(|client| client.is_alt_screen(terminal));
        let rows = dy / self.metrics().cell_h;
        if reported || alt || !self.ease_by(terminal, rows) {
            self.wheel_by(terminal, at, dy, mods, false);
        }
    }

    /// Page Up and Down, half pages too, on the focused pane: eased
    /// through history like a wheel's notch, else at once.
    pub(crate) fn page(&mut self, halves: i64, tx: &mut Tx) {
        let terminal = self.shown_resource().cloned();
        let rows = self.page_rows(halves);
        let history = terminal.as_ref().is_some_and(|terminal| {
            self.connection
                .client
                .as_ref()
                .is_some_and(|client| !client.is_alt_screen(terminal))
        });
        let eased = history
            && terminal
                .as_ref()
                .is_some_and(|terminal| self.ease_by(terminal, -(rows as f32)));
        if eased {
            self.wake_ease(tx);
        } else {
            self.scroll_page(halves);
        }
    }
}
