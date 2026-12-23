//! Trackpad gestures over the panes, as a Mac's apps take them: spread two
//! fingers over a pane to zoom it and pinch them to restore the split, a
//! two-finger double tap toggles zoom, and a sideways two-finger swipe that
//! starts at the sidebar's edge shows or hides the sidebar.
//!
//! A pinch zooms once its spread passes [`PINCH`] and does nothing more
//! until the fingers lift, so a slow, wavering pinch never flips zoom back
//! and forth. Until then the pane follows the fingers a little
//! ([`pinch_scale`]), and settles back when they let go short of it. Ctrl
//! and the wheel's pinch (Ctrl + wheel) are not a gesture here. The galaxy
//! keeps its own pinch. `[rune] trackpad-gestures = false` turns all of
//! this off.

use phux_protocol::ids::ResourceId;
use rune::{GesturePhase, MagnifyEvent, Tx, WheelEvent};

use super::Desk;

/// How far a pinch spreads (or closes, negative) before it toggles zoom.
const PINCH: f32 = 0.25;

/// How much of its spread a pinched pane follows: a whole [`PINCH`] draws
/// it 4% larger.
const FOLLOW: f32 = 0.16;

/// How near the sidebar's edge, in points, a swipe that moves it starts.
const EDGE: f32 = 24.0;

/// How far sideways a swipe goes before it moves the sidebar.
const SWIPE: f32 = 60.0;

/// The gestures under way.
#[derive(Debug, Default)]
pub(crate) struct Gestures {
    pinch: Option<Pinch>,
    swipe: Option<Swipe>,
    /// The pane the last pinch was over: it settles back to its size.
    pinched: Option<ResourceId>,
}

#[derive(Debug)]
struct Pinch {
    pane: ResourceId,
    /// The spread since the fingers touched: the deltas' sum.
    spread: f32,
    /// It has zoomed or restored the pane, and does nothing more.
    done: bool,
}

#[derive(Debug, Default)]
struct Swipe {
    dx: f32,
    dy: f32,
    done: bool,
}

/// The scale a pane under a pinch of `spread` draws at.
pub(crate) fn pinch_scale(spread: f32) -> f32 {
    1.0 + spread.clamp(-PINCH, PINCH) * FOLLOW
}

impl Desk {
    /// Whether trackpad gestures act over the panes: a desktop window with
    /// the setting on.
    const fn gestures_on(&self) -> bool {
        self.settings.trackpad_gestures && self.phone.is_none()
    }

    /// A pinch over `pane`. True when it is the panes' gesture.
    pub fn magnify(&mut self, pane: &ResourceId, event: MagnifyEvent) -> bool {
        if !self.gestures_on() || event.wheel {
            return false;
        }
        let zoomed = self.connection.zoomed.is_some();
        let gestures = &mut self.connection.pointer.gestures;
        if event.phase == GesturePhase::Ended {
            gestures.pinch = None;
            return true;
        }
        let pinch = gestures.pinch.get_or_insert_with(|| Pinch {
            pane: pane.clone(),
            spread: 0.0,
            done: false,
        });
        // One pinch, one pane: the one the fingers touched down over.
        if &pinch.pane != pane {
            return true;
        }
        gestures.pinched = Some(pane.clone());
        pinch.spread += event.delta;
        if pinch.done {
            return true;
        }
        let toggles = (pinch.spread >= PINCH && !zoomed) || (pinch.spread <= -PINCH && zoomed);
        if toggles {
            pinch.done = true;
            let pane = pinch.pane.clone();
            self.focus_pane(&pane);
            self.toggle_zoom();
        }
        true
    }

    /// [`Self::magnify`] from an input handler. Rune snaps continuous pinch
    /// moves by default; the pane still follows the fingers at once, but a
    /// pinch that toggles zoom animates the split on its stage spring.
    pub fn magnify_tx(&mut self, pane: &ResourceId, event: MagnifyEvent, tx: &mut Tx) -> bool {
        let zoomed = self.connection.zoomed.is_some();
        let taken = self.magnify(pane, event);
        if taken && self.connection.zoomed.is_some() != zoomed {
            tx.animated();
        }
        taken
    }

    /// A two-finger double tap over `pane`: zoom it, or restore the split.
    pub fn smart_magnify(&mut self, pane: &ResourceId) -> bool {
        if !self.gestures_on() {
            return false;
        }
        self.focus_pane(pane);
        self.toggle_zoom();
        true
    }

    /// The scale `pane` draws at under the fingers: `Some` while a pinch
    /// follows them, `Some(1.0)` once the last one has let go or zoomed,
    /// and `None` for a pane no pinch has touched.
    pub(crate) fn pinch(&self, pane: &ResourceId) -> Option<(f32, bool)> {
        let gestures = &self.connection.pointer.gestures;
        if gestures.pinched.as_ref() != Some(pane) {
            return None;
        }
        let held = gestures
            .pinch
            .as_ref()
            .filter(|pinch| &pinch.pane == pane && !pinch.done);
        Some(held.map_or((1.0, false), |pinch| (pinch_scale(pinch.spread), true)))
    }

    /// A trackpad's scroll over `pane` at `x` points into its grid: a
    /// sideways swipe from the sidebar's edge shows or hides the sidebar.
    /// What scrolls history is untouched: the caller still scrolls.
    pub(crate) fn swipe(&mut self, pane: &ResourceId, x: f32, event: &WheelEvent) {
        let trackpad = event.precise && !event.notch && !event.momentum && !event.touch;
        if !self.gestures_on() || !trackpad {
            self.connection.pointer.gestures.swipe = None;
            return;
        }
        match event.phase {
            GesturePhase::Began => {
                let near = self.near_sidebar_edge(pane, x);
                self.connection.pointer.gestures.swipe = near.then(Swipe::default);
            }
            GesturePhase::Ended => self.connection.pointer.gestures.swipe = None,
            GesturePhase::Moved => self.swipe_moved(event.dx, event.dy),
        }
    }

    fn swipe_moved(&mut self, dx: f32, dy: f32) {
        let Some(swipe) = self.connection.pointer.gestures.swipe.as_mut() else {
            return;
        };
        swipe.dx += dx;
        swipe.dy += dy;
        let sideways = swipe.dx.abs() >= SWIPE && swipe.dx.abs() > 2.0 * swipe.dy.abs();
        if swipe.done || !sideways {
            return;
        }
        swipe.done = true;
        // The fingers' way: rightward brings the sidebar in from the left.
        let show = swipe.dx > 0.0;
        if show != self.sidebar_shown() {
            self.toggle_sidebar();
        }
    }

    /// Whether `x` points into `pane`'s grid is within [`EDGE`] of the
    /// stage's leading edge, where the sidebar meets it.
    fn near_sidebar_edge(&self, pane: &ResourceId, x: f32) -> bool {
        let Some(origin) = self.connection.origins.get(pane) else {
            return false;
        };
        let stage = self.connection.pane_stage_origin[0];
        origin[0] + x - stage <= EDGE
    }
}

#[cfg(test)]
mod tests;
