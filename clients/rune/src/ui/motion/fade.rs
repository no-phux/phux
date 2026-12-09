//! Fades a window's own clock plays, whatever caused the change: a
//! connection's waits and first picture arrive from a poll, which Rune
//! lands in one frame unless it asks for motion (`desk/arrivals.rs`), and
//! a new connection's picture never asks. A [`Fade`] is made by the desk
//! when the change happens; it is timed here, on the tokens' springs, the
//! first time it is drawn, and plays from the frame its element binds it
//! (`rune::Tween`). Under Reduce Motion the springs are none: it lands.

use std::cell::OnceCell;
use std::time::Duration;

use rune::{El, Live, SpringPair, Tween};

use super::super::tokens::Tokens;

/// One fade in or out, played once from the frame it is first drawn.
#[derive(Default)]
pub(crate) struct Fade {
    out: bool,
    /// Already played: drawn at full from the start.
    landed: bool,
    opacity: OnceCell<Tween<f32>>,
    rise: OnceCell<Tween<[f32; 2]>>,
}

impl std::fmt::Debug for Fade {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Fade")
            .field("out", &self.out)
            .field("landed", &self.landed)
            .finish_non_exhaustive()
    }
}

impl Fade {
    /// From nothing to full.
    pub(crate) fn appear() -> Self {
        Self::default()
    }

    /// Already at full: what was there before anything faded.
    pub(crate) fn landed() -> Self {
        Self {
            landed: true,
            ..Self::default()
        }
    }

    /// From full to nothing.
    pub(crate) fn vanish() -> Self {
        Self {
            out: true,
            ..Self::default()
        }
    }

    /// How long it plays on `springs`: their entrance in, their exit out.
    fn secs(&self, springs: SpringPair, t: &Tokens) -> Duration {
        if t.motion.reduced || self.landed {
            return Duration::ZERO;
        }
        let spring = if self.out {
            springs.exit
        } else {
            springs.enter
        };
        Duration::from_secs_f32(spring.duration.max(0.0))
    }

    fn opacity(&self, springs: SpringPair, t: &Tokens) -> &Tween<f32> {
        let (from, to) = match (self.out, self.landed) {
            (true, _) => (1.0, 0.0),
            (false, true) => (1.0, 1.0),
            (false, false) => (0.0, 1.0),
        };
        self.opacity
            .get_or_init(|| Tween::linear(from, to, self.secs(springs, t)))
    }
}

/// `e` fading as `fade` says, on `springs`.
pub(crate) fn faded(e: El, fade: &Fade, springs: SpringPair, t: &Tokens) -> El {
    e.live_opacity(fade.opacity(springs, t))
}

/// `e` fading as `fade` says and rising `by` points into its place as it
/// comes (staying where it is as it goes): a notice settling in.
pub(crate) fn risen(e: El, fade: &Fade, by: f32, springs: SpringPair, t: &Tokens) -> El {
    let e = faded(e, fade, springs, t);
    if fade.out {
        return e;
    }
    let rise = fade
        .rise
        .get_or_init(|| Tween::linear([0.0, by], [0.0, 0.0], fade.secs(springs, t)));
    e.live_offset(rise)
}

/// A picture held while the window can't update it, `level` its opacity:
/// it dims and comes back on `springs`' entrance, or at once under Reduce
/// Motion.
pub(crate) fn dimmed(e: El, level: &Live<f32>, springs: SpringPair, t: &Tokens) -> El {
    if t.motion.reduced {
        e.live_opacity(level)
    } else {
        e.live_opacity(level.smooth(springs.enter))
    }
}
