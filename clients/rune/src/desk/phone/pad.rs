//! The accessory bar's arrow pad, as a phone's cursor pads feel: an arrow
//! per step dragged, more of them the faster the finger goes (the shape
//! of pointer acceleration), and arrows that keep coming while the finger
//! rests away from where it landed, faster the further out it rests.

use std::time::Duration;

use rune::{Key, Mods, Phase, Tx};

use super::Soft;
use super::haptics::Feedback;
use crate::desk::Desk;

/// Points the pad travels per arrow at a slow drag.
pub(super) const STEP: f32 = 16.0;
/// At or below this speed, in points a second, a step is a step.
const SLOW: f32 = 150.0;
/// At or above this speed a point of travel counts [`MOST`] times.
const FAST: f32 = 800.0;
const MOST: f32 = 3.0;
/// How far out from where it landed a still finger rests before its axis
/// repeats, how long it rests first, and how near it comes back to stop.
const OUT: f32 = 2.0 * STEP;
const DELAY: f64 = 0.35;
const BACK: f32 = STEP;
/// A finger within this of where it settled is still resting.
const STILL: f32 = STEP / 2.0;
/// Repeats a second at [`OUT`], rising to the most at [`FULL_AT`].
const RATE: [f32; 2] = [8.0, 30.0];
const FULL_AT: f32 = 6.0 * STEP;
/// The most repeats one late tick sends: a stalled frame never floods.
const BURST: i32 = 4;

/// One drag on the pad.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Pad {
    /// The drag's travel from where it landed, at its latest move.
    travel: [f32; 2],
    /// The travel and clock speed was last measured from.
    sampled: ([f32; 2], f64),
    /// Points a second, the finger's latest speed.
    speed: f32,
    /// Steps owed on each axis, short of a whole arrow.
    owed: [f32; 2],
    /// Where the finger settled, and since when.
    settled: ([f32; 2], f64),
    /// The axis repeating and when its next arrow is due.
    repeat: Option<(usize, f64)>,
    /// The furthest the finger got from where it landed.
    far: f32,
}

impl Pad {
    pub(super) fn down(now: f64) -> Self {
        Self {
            sampled: ([0.0; 2], now),
            settled: ([0.0; 2], now),
            ..Self::default()
        }
    }

    /// How much a point of travel counts at the finger's speed.
    fn gain(&self) -> f32 {
        let fast = ((self.speed - SLOW) / (FAST - SLOW)).clamp(0.0, 1.0);
        (MOST - 1.0).mul_add(fast, 1.0)
    }

    /// The finger at `travel`: the arrows it sends on each axis, signed.
    /// A repeating finger steers the repeat instead, until it comes back.
    pub(super) fn moved(&mut self, travel: [f32; 2], now: f64) -> [i32; 2] {
        let delta = [travel[0] - self.travel[0], travel[1] - self.travel[1]];
        self.travel = travel;
        self.far = self.far.max(travel[0].hypot(travel[1]));
        let (from, at) = self.sampled;
        if now > at {
            let moved = (travel[0] - from[0]).hypot(travel[1] - from[1]);
            self.speed = moved / crate::num::narrow(now - at);
            self.sampled = (travel, now);
        }
        let (rest, _) = self.settled;
        if (travel[0] - rest[0]).hypot(travel[1] - rest[1]) > STILL {
            self.settled = (travel, now);
        }
        if let Some((axis, _)) = self.repeat {
            if travel[axis].abs() >= BACK {
                return [0; 2];
            }
            self.repeat = None;
            self.owed = [0.0; 2];
            return [0; 2];
        }
        let gain = self.gain();
        [0, 1].map(|axis| {
            self.owed[axis] += delta[axis] * gain / STEP;
            let whole = self.owed[axis].trunc();
            self.owed[axis] -= whole;
            crate::num::sat_i32(whole)
        })
    }

    /// A touch that never left where it landed: a tap, not a drag.
    fn tapped(&self) -> bool {
        self.far < STILL
    }

    /// The repeats due by `now`, signed on their axis, and how long until
    /// the pad next needs a tick.
    pub(super) fn tick(&mut self, now: f64) -> (Option<(usize, i32)>, Option<f64>) {
        let axis = usize::from(self.travel[1].abs() > self.travel[0].abs());
        let (_, since) = self.settled;
        if self.repeat.is_none() && self.travel[axis].abs() >= OUT {
            if now - since < DELAY {
                return (None, Some(since + DELAY - now));
            }
            self.repeat = Some((axis, since + DELAY));
        }
        let Some((axis, due)) = self.repeat else {
            return (None, None);
        };
        let out = self.travel[axis].abs();
        let full = ((out - OUT) / (FULL_AT - OUT)).clamp(0.0, 1.0);
        let period = 1.0 / f64::from((RATE[1] - RATE[0]).mul_add(full, RATE[0]));
        // Every arrow whose time has come, the next one period on; behind
        // by more than a burst, the next is a period from now.
        let late = ((now - due) / period).floor() + 1.0;
        let count = crate::num::sat_i32(late.max(0.0));
        let due = if count > BURST {
            now + period
        } else {
            period.mul_add(f64::from(count), due)
        };
        let count = count.min(BURST);
        self.repeat = Some((axis, due));
        let arrows = (count > 0).then(|| (axis, count * sign(self.travel[axis])));
        (arrows, Some(due - now))
    }
}

const fn sign(value: f32) -> i32 {
    if value < 0.0 { -1 } else { 1 }
}

/// The keys for `count` arrows on `axis`: right or down forward.
const fn arrows(axis: usize, count: i32) -> (Key, u32) {
    let key = match (axis, count > 0) {
        (0, true) => Key::Right,
        (0, false) => Key::Left,
        (_, true) => Key::Down,
        (_, false) => Key::Up,
    };
    (key, count.unsigned_abs())
}

impl Desk {
    /// The arrow pad: arrows as the finger travels, accelerated by its
    /// speed, and repeating while it rests out from where it landed.
    pub fn pad_drag(&mut self, phase: Phase, dx: f32, dy: f32, tx: &mut Tx) {
        let now = tx.clock();
        let Some(phone) = self.phone.as_mut() else {
            return;
        };
        if phase == Phase::Down {
            phone.pad = Some(Pad::down(now));
        }
        let Some(pad) = phone.pad.as_mut() else {
            return;
        };
        let sent = pad.moved([dx, dy], now);
        // A move during a repeat steers it, and the tick has already moved
        // past the repeats come due: send them, or jitter eats the repeat.
        let (due, wake) = pad.tick(now);
        let tapped = phase == Phase::Up && pad.tapped();
        if phase == Phase::Up {
            phone.pad = None;
        } else if let Some(wake) = wake {
            tx.wake_after(Duration::from_secs_f64(wake));
        }
        let mut sent = vec![arrows(0, sent[0]), arrows(1, sent[1])];
        sent.extend(due.map(|(axis, count)| arrows(axis, count)));
        if sent.iter().any(|(_, count)| *count > 0) {
            self.stop_pad_lesson();
        }
        self.send_arrows(&sent, tx);
        // A tap sends nothing: it asks how the pad works.
        if tapped {
            self.replay_pad_lesson(tx);
        }
    }

    /// A poll: the repeats a resting finger has come due for.
    pub(super) fn pad_tick(&mut self, tx: &mut Tx) {
        let now = tx.clock();
        let Some(pad) = self.phone.as_mut().and_then(|p| p.pad.as_mut()) else {
            return;
        };
        let (due, wake) = pad.tick(now);
        if let Some(wake) = wake {
            tx.wake_after(Duration::from_secs_f64(wake));
        }
        if let Some((axis, count)) = due {
            self.send_arrows(&[arrows(axis, count)], tx);
        }
    }

    /// Each arrow in turn, with one tick for the batch.
    fn send_arrows(&mut self, sent: &[(Key, u32)], tx: &mut Tx) {
        let mut any = false;
        for (key, count) in sent {
            for _ in 0..*count {
                self.soft(&Soft::Key(key.clone()), tx);
                any = true;
            }
        }
        if any {
            self.phone_feedback(Feedback::Step, tx);
        }
    }

    /// A key from the drawn keyboard or the accessory bar, for a shown
    /// surface that takes input; true when the surface took it.
    pub(in crate::desk) fn document_soft(&mut self, soft: &Soft) -> bool {
        match soft {
            Soft::Char(c) => self.document_text(&c.to_string()),
            Soft::Key(key) => self.document_typed_key(key, Mods::default()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 120.0;

    /// A drag of `moves` moves of `by` points across, one a frame; the
    /// arrows it sent.
    fn drag(pad: &mut Pad, by: f32, moves: usize, mut now: f64) -> (i32, f64) {
        let mut sent = 0;
        let mut x = pad.travel[0];
        for _ in 0..moves {
            now += FRAME;
            x += by;
            sent += pad.moved([x, 0.0], now)[0];
            sent += pad.tick(now).0.map_or(0, |(_, n)| n);
        }
        (sent, now)
    }

    /// Ticks at 120 Hz for `frames`; the arrows they sent.
    fn rest(pad: &mut Pad, frames: u32, mut now: f64) -> (i32, f64) {
        let mut sent = 0;
        for _ in 0..frames {
            now += FRAME;
            sent += pad.tick(now).0.map_or(0, |(_, n)| n);
        }
        (sent, now)
    }

    #[test]
    fn a_slow_drag_sends_an_arrow_a_step() {
        let mut pad = Pad::down(0.0);
        // 64 points at 120 points a second.
        let (sent, _) = drag(&mut pad, 1.0, 64, 0.0);
        assert_eq!(sent, 4);
        let mut back = Pad::down(0.0);
        let (sent, _) = drag(&mut back, -0.5, 40, 0.0);
        assert_eq!(sent, -1, "either way, a whole step at a time");
    }

    #[test]
    fn a_fast_drag_sends_more_for_the_same_travel() {
        let mut pad = Pad::down(0.0);
        // 64 points at 960 points a second.
        let (sent, _) = drag(&mut pad, 8.0, 8, 0.0);
        assert!((9..=12).contains(&sent), "{sent}");
    }

    #[test]
    fn a_finger_resting_out_repeats_until_it_comes_back_or_lifts() {
        let mut pad = Pad::down(0.0);
        let (first, now) = drag(&mut pad, 1.0, 40, 0.0);
        assert_eq!(first, 2);
        assert_eq!(pad.tick(now).1.map(|w| w > 0.3), Some(true), "waits");
        let (held, now) = rest(&mut pad, 120, now);
        assert!(held >= 6, "{held} repeats in a second at 40 points");
        // Pushed further out: faster.
        assert_eq!(pad.moved([100.0, 0.0], now), [0, 0], "steers, no arrows");
        let (fast, now) = rest(&mut pad, 60, now);
        assert!(fast >= 13, "{fast} at the full rate");
        // Back within a step of where it landed: no more.
        assert_eq!(pad.moved([10.0, 0.0], now), [0, 0]);
        let (after, _) = rest(&mut pad, 120, now);
        assert_eq!(after, 0);
    }

    #[test]
    fn a_stalled_tick_sends_a_burst_at_most() {
        let mut pad = Pad::down(0.0);
        let (_, now) = drag(&mut pad, 1.0, 40, 0.0);
        let (due, _) = pad.tick(now + 5.0);
        assert_eq!(due, Some((0, BURST)));
    }
}
