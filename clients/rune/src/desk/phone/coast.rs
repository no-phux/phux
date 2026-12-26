//! A lifted scroll coasts on, as a phone's scroll view does: the finger's
//! speed decays by friction, one wheel step a frame, until it is spent or
//! history ends. A finger landing on it catches it.

use std::time::Duration;

use phux_protocol::ids::ResourceId;
use rune::{Mods, Tx};

use super::super::Desk;
use super::swipe::Across;
use crate::num;

/// The slowest lift, in points a second, that coasts on.
pub(super) const FLING_MIN: f32 = 80.0;
/// A coast slower than this has stopped.
pub(super) const FLING_STOP: f32 = 24.0;
/// How fast a coast decays, per second: a system scroll view's rate over
/// history, and a quicker stop where each row is a key or a wheel event
/// sent to a program.
pub(super) const FRICTION: f32 = 2.0;
pub(super) const FRICTION_PROGRAM: f32 = 5.0;
/// The longest step one tick coasts, in seconds, after a stalled frame.
pub(super) const MAX_STEP: f64 = 0.05;
/// The desktop `--phone` window's next step. A native host instead keeps
/// its display link running while a coast is live ([`Desk::phone_driving_frames`]),
/// so each step lands on a vsync; this wake only covers a frame that drew
/// nothing, which pauses the link.
pub(super) const FRAME: Duration = Duration::from_millis(8);

#[derive(Debug, Clone)]
pub(crate) struct Fling {
    terminal: ResourceId,
    at: [f32; 2],
    velocity: f32,
    stamp: f64,
}

impl Desk {
    /// A scrolling finger lifted at `time` (on its samples' clock), `down`
    /// its vertical travel: a quick enough lift coasts on.
    pub(super) fn release_scroll(
        &mut self,
        terminal: ResourceId,
        at: [f32; 2],
        down: &Across,
        time: f64,
    ) {
        let velocity = down.velocity(time);
        if velocity.abs() < FLING_MIN {
            return;
        }
        let clock = self.clock;
        if let Some(phone) = self.phone.as_mut() {
            phone.fling = Some(Fling {
                terminal,
                at,
                velocity,
                stamp: clock,
            });
        }
    }

    pub(super) fn coast(&mut self, tx: &mut Tx) -> bool {
        let clock = self.clock;
        let Some(fling) = self.phone.as_ref().and_then(|p| p.fling.clone()) else {
            return false;
        };
        let focused = self
            .connection
            .shown
            .as_ref()
            .is_some_and(|s| s.resource == fling.terminal);
        if !focused || self.modal().is_some() {
            self.stop_coast();
            return false;
        }
        if self.coast_ended(&fling) {
            self.bounce(&fling.terminal, fling.velocity);
            self.stop_coast();
            return false;
        }
        let dt = num::narrow((clock - fling.stamp).clamp(0.0, MAX_STEP));
        let [x, y] = fling.at;
        self.wheel(&fling.terminal, x, y, fling.velocity * dt, Mods::default());
        let friction = if self.scrolls_history(&fling.terminal) {
            FRICTION
        } else {
            FRICTION_PROGRAM
        };
        let velocity = fling.velocity * (-friction * dt).exp();
        if velocity.abs() < FLING_STOP {
            self.stop_coast();
        } else if let Some(phone) = self.phone.as_mut() {
            phone.fling = Some(Fling {
                velocity,
                stamp: clock,
                ..fling
            });
            tx.wake_after(FRAME);
        }
        dt > 0.0
    }

    /// Typing, a new gesture or a covered terminal ends a coast.
    pub(in crate::desk) fn stop_coast(&mut self) {
        if let Some(phone) = self.phone.as_mut() {
            phone.fling = None;
        }
    }

    /// Local history, not a pager's arrows or a program's own wheel.
    pub(super) fn scrolls_history(&self, terminal: &ResourceId) -> bool {
        !self.tracks_mouse(terminal)
            && self
                .connection
                .client
                .as_ref()
                .is_none_or(|client| !client.is_alt_screen(terminal))
    }

    /// History has an end to stop at; a program's scrolling does not say.
    fn coast_ended(&self, fling: &Fling) -> bool {
        if !self.scrolls_history(&fling.terminal) {
            return false;
        }
        let frame = self
            .view_of(&fling.terminal)
            .zip(self.connection.client.as_ref())
            .and_then(|(view, client)| client.acquire_view(view));
        frame.is_none_or(|frame| {
            if fling.velocity > 0.0 {
                frame.scrollbar.offset == 0
            } else {
                frame.scrollbar.at_tail()
            }
        })
    }
}
