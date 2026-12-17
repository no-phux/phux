//! First-use lessons for the accessory bar, for the first few launches
//! that show it: the key strip nudges sideways to say it scrolls, then a
//! finger drags around the arrow pad. Tapping the pad replays the finger.

use std::time::Duration;

use rune::{Live, Tx};

use crate::desk::Desk;

/// Launches that play the lessons on their own.
const LAUNCHES: u32 = 3;
const PREF: &str = "accessory_lessons";
/// After the bar shows: the nudge, its return, then the pad's finger.
const NUDGE: f64 = 0.6;
const NUDGE_BACK: f64 = 1.2;
const DONE: u8 = 2;
const PAD: f64 = 1.8;
/// How far the strip nudges, and the finger strays from the pad's middle.
pub(crate) const NUDGE_BY: f32 = 72.0;
const REACH: f32 = 10.0;
/// The finger's path: a stop every [`BEAT`], right, left, up and down.
const BEAT: f64 = 0.4;
const PATH: [[f32; 2]; 9] = [
    [0.0, 0.0],
    [REACH, 0.0],
    [0.0, 0.0],
    [-REACH, 0.0],
    [0.0, 0.0],
    [0.0, -REACH],
    [0.0, 0.0],
    [0.0, REACH],
    [0.0, 0.0],
];

#[derive(Clone)]
pub struct Lessons {
    /// The pad's demo finger: its offset from the pad's middle, and opacity.
    pub finger: Live<[f32; 2]>,
    pub shown: Live<f32>,
    /// When the bar's lessons began, this launch.
    began: Option<f64>,
    /// When the pad's finger began, while it plays.
    pad: Option<f64>,
    /// The strip's nudge: out, back, then done.
    nudge: u8,
}

impl Default for Lessons {
    fn default() -> Self {
        Self {
            finger: Live::new([0.0; 2]),
            shown: Live::new(0.0),
            began: None,
            pad: None,
            nudge: DONE,
        }
    }
}

impl std::fmt::Debug for Lessons {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lessons")
            .field("began", &self.began)
            .field("pad", &self.pad)
            .finish_non_exhaustive()
    }
}

impl Lessons {
    /// Whether the pad's finger is showing: the view mounts it.
    pub(crate) fn playing(&self) -> bool {
        self.shown.get() > 0.5
    }
}

/// Where the finger is `elapsed` into its path; `None` once it is done.
fn finger_at(elapsed: f64) -> Option<[f32; 2]> {
    let beat = (elapsed / BEAT).floor();
    (beat >= 0.0)
        .then(|| PATH.get(crate::num::sat_i32(beat).unsigned_abs() as usize))
        .flatten()
        .copied()
}

impl Desk {
    /// A poll: start this launch's lessons when the bar first shows, and
    /// move whatever is playing along.
    /// True when the finger came or went, so the view mounts or drops it.
    pub(super) fn lessons_tick(&mut self, tx: &mut Tx) -> bool {
        let now = tx.clock();
        let typing = self.phone_typing();
        let Some(phone) = self.phone.as_mut() else {
            return false;
        };
        if phone.lessons.began.is_none() && typing {
            phone.lessons.began = Some(now);
            let seen = self.prefs.get::<u32>(PREF).unwrap_or(0);
            if seen >= LAUNCHES {
                return false;
            }
            let _ = self.prefs.set(PREF, &(seen + 1));
            phone.lessons.pad = Some(now + PAD);
            phone.lessons.nudge = 0;
            tx.wake_after(Duration::from_secs_f64(NUDGE));
            return false;
        }
        let Some(began) = phone.lessons.began else {
            return false;
        };
        let since = now - began;
        // A finger on the bar has the strip: the nudge gives way.
        let due = [NUDGE, NUDGE_BACK].get(usize::from(phone.lessons.nudge));
        if phone.pad.is_some() {
            phone.lessons.nudge = DONE;
        } else if let Some(&due) = due {
            if since >= due {
                let to = if phone.lessons.nudge == 0 {
                    NUDGE_BY
                } else {
                    0.0
                };
                tx.scroll_to("phone-strip", to, 0.0);
                phone.lessons.nudge += 1;
                if phone.lessons.nudge == 1 {
                    tx.wake_after(Duration::from_secs_f64((NUDGE_BACK - since).max(0.0)));
                }
            } else {
                tx.wake_after(Duration::from_secs_f64(due - since));
            }
        }
        self.play_pad_lesson(now, tx)
    }

    fn play_pad_lesson(&mut self, now: f64, tx: &mut Tx) -> bool {
        let Some(lessons) = self.phone.as_mut().map(|p| &mut p.lessons) else {
            return false;
        };
        let was = lessons.playing();
        let Some(start) = lessons.pad else {
            return false;
        };
        if now < start {
            tx.wake_after(Duration::from_secs_f64(start - now));
            return false;
        }
        if let Some(at) = finger_at(now - start) {
            lessons.finger.set(at);
            lessons.shown.set(1.0);
            let next = BEAT - (now - start) % BEAT;
            tx.wake_after(Duration::from_secs_f64(next));
        } else {
            lessons.pad = None;
            lessons.shown.set(0.0);
        }
        was != lessons.playing()
    }

    /// A tap on the pad asks how it works: show the finger now.
    pub(super) fn replay_pad_lesson(&mut self, tx: &mut Tx) {
        let now = tx.clock();
        if let Some(phone) = self.phone.as_mut() {
            phone.lessons.pad = Some(now);
        }
        let _ = self.play_pad_lesson(now, tx);
    }

    /// A real drag on the pad: the finger it was shown has done its job.
    pub(super) fn stop_pad_lesson(&mut self) {
        if let Some(phone) = self.phone.as_mut()
            && phone.lessons.pad.take().is_some()
        {
            phone.lessons.shown.set(0.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_finger_walks_the_path_then_stops() {
        assert_eq!(finger_at(0.0), Some([0.0, 0.0]));
        assert_eq!(finger_at(BEAT * 1.5), Some([REACH, 0.0]));
        assert_eq!(finger_at(BEAT * 5.5), Some([0.0, -REACH]));
        assert_eq!(finger_at(BEAT * 9.0), None);
    }
}
