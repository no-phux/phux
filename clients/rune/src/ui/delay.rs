//! Waiting a person should almost never see. A wait says so only once it
//! has lasted long enough to notice ([`SHOW_AFTER`], as a pane's first
//! frame waits in `desk::shown::opening`), and then fades in rather than
//! popping; a wait over sooner shows nothing at all. What was on screen
//! before stays meanwhile, at its size, under a [`veil`] once the wait is
//! noticeable, so nothing jumps when the answer lands.
//!
//! Rune's render clock times it: a sequence holds the element unseen for
//! the delay from the frame it mounts, then fades it in. So a wait a poll
//! started (a server's answer, a listing) waits as one a press started
//! does. Mounted again, it waits again; one gone before its delay was
//! never drawn.
//!
//! Under Reduce Motion (and Animation Off) Rune lands a sequence at once,
//! and lands a delayed entrance at once too whenever no input caused the
//! commit, as with a poll's. So there the window times each wait itself:
//! its mount starts it in [`Waits`] and wakes the window when it is due;
//! it keeps its place unseen while pending; the poll that finds it due
//! shows it, landing at once as everything does there. Every wait is
//! keyed, and its key names it in [`Waits`].

use std::collections::HashMap;
use std::time::Duration;

use rune::{Beat, Color, Easing, El, Sequence, Tx, el};
use rune_kit::{Loader, Spinner};

use super::Cover;
use super::motion;
use super::tokens::{Paint, Tokens};
use crate::desk::Desk;

/// How long a wait stays quiet before it says so, in seconds.
pub(crate) const SHOW_AFTER: f64 = 0.2;
/// A machine's first listing: an ssh round trip is often just past
/// [`SHOW_AFTER`], and its heading already says the machine is there.
#[cfg(feature = "opencode-view")]
pub(crate) const LIST_AFTER: f64 = 0.3;
/// How long a sent answer goes unremarked beyond its button.
pub(crate) const SLOW_AFTER: f64 = 2.0;

/// How long the fade in takes once the wait has been long enough.
const FADE: f64 = 0.2;

/// Unseen, then seen: the fade a delayed element plays after its wait.
const REVEAL: &[Beat] = &[
    Beat::new(0.0).opacity(Color::TRANSPARENT.a),
    Beat::new(FADE).easing(Easing::EASE_OUT),
];

/// The waits the window times itself under Reduce Motion, by key, each
/// with the clock it is due at. A wait is here only while it is pending,
/// so one mounted again starts again, and none outlives its delay.
#[derive(Debug, Default)]
pub(crate) struct Waits {
    due: HashMap<String, f64>,
}

impl Waits {
    /// Whether the wait keyed `key` is still too short to show.
    fn pending(&self, key: &str) -> bool {
        self.due.contains_key(key)
    }

    /// The wait keyed `key` mounted; it is due at `due`.
    pub(crate) fn begin(&mut self, key: String, due: f64) {
        self.due.insert(key, due);
    }

    /// Retire the waits due by `clock`. True when any was, so the view
    /// runs again and shows it.
    pub(crate) fn tend(&mut self, clock: f64) -> bool {
        let before = self.due.len();
        self.due.retain(|_, due| *due > clock);
        self.due.len() != before
    }
}

/// `e`, unseen for `wait` seconds after it mounts, then faded in. `e` is
/// keyed: under Reduce Motion its key names its wait in `waits`.
pub(crate) fn after(e: El, wait: f64, waits: &Waits, t: &Tokens) -> El {
    if !t.motion.reduced {
        return e.sequence(Sequence::new(REVEAL).delay(wait));
    }
    let e = e.transition(motion::fade(t));
    let key = e.key_ref().map(str::to_owned);
    debug_assert!(key.is_some(), "a wait is keyed");
    let Some(key) = key.filter(|_| wait > 0.0) else {
        return e;
    };
    // Until its mount has started it, a wait is not pending, but that
    // commit is never drawn: the mount's own commits before the frame paints.
    let hidden = waits.pending(&key);
    let e = e.on_mount(move |d: &mut Desk, tx: &mut Tx| {
        d.begin_wait(key.clone(), wait);
        tx.wake_after(Duration::from_secs_f64(wait));
    });
    if hidden {
        e.opacity(Color::TRANSPARENT.a).a11y_hidden()
    } else {
        e
    }
}

/// `e` shown only once its wait is long enough to notice.
pub(crate) fn shown(e: El, waits: &Waits, t: &Tokens) -> El {
    after(e, SHOW_AFTER, waits, t)
}

/// `e` faded in from the frame it mounts: content arriving where its
/// place already stood, so it never pops.
pub(crate) fn fade_in(e: El, t: &Tokens) -> El {
    if t.motion.reduced {
        return e.transition(motion::fade(t));
    }
    e.sequence(Sequence::new(REVEAL))
}

/// A single round-ended arc stays legible in small desktop controls. Its
/// timer sleeps between samples and stops when the window loses focus or
/// motion is off. The phone keeps its familiar dot sweep.
pub(in crate::ui) fn indicator(size: f32, ink: Color, t: &Tokens) -> El {
    if t.touch() {
        return Spinner::new().size(size).color(ink).build(&t.kit);
    }
    Loader::new()
        .size(size)
        .color(ink)
        .period(1.2)
        .fps(24.0)
        .paused(!t.motion.breathe)
        .build(&t.kit)
}

/// The indicator at `size` in the dim ink, once the wait is noticeable.
/// What it means is said by its control, so it reads as nothing itself.
pub(crate) fn spinner(key: impl rune::IntoMemoKey, size: f32, waits: &Waits, t: &Tokens) -> El {
    let spin = indicator(size, t.roles.text.dim.paint(), t)
        .key(key)
        .a11y_hidden();
    shown(spin, waits, t)
}

/// Laid over what a wait will replace: the scrim, once the wait is
/// noticeable, so the old content reads as on its way out while it keeps
/// its place. It takes no pointer.
pub(crate) fn veil(key: impl rune::IntoMemoKey, waits: &Waits, t: &Tokens) -> El {
    let scrim = el()
        .key(key)
        .cover()
        .fill(t.roles.layer.scrim.paint())
        .inert()
        .a11y_hidden();
    shown(scrim, waits, t)
}

#[cfg(test)]
mod tests;
