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
//! does, with no clock or wake of the window's own. Mounted again, it
//! waits again; one gone before its delay was never drawn. Under Reduce
//! Motion a sequence lands at once, so the entrance waits out the delay
//! instead (`El::enter_delay`), and fades on the short reduced fade.

use rune::{Beat, Color, Easing, El, Sequence, el};
use rune_kit::Spinner;

use super::Cover;
use super::motion;
use super::tokens::{Paint, Tokens};

/// How long a wait stays quiet before it says so, in seconds.
pub(crate) const SHOW_AFTER: f64 = 0.2;
/// A machine's first listing: an ssh round trip is often just past
/// [`SHOW_AFTER`], and its heading already says the machine is there.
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

/// `e`, unseen for `wait` seconds after it mounts, then faded in.
pub(crate) fn after(e: El, wait: f64, t: &Tokens) -> El {
    if t.motion.reduced {
        return e
            .transition(motion::fade(t))
            .enter_delay(crate::num::narrow(wait));
    }
    e.sequence(Sequence::new(REVEAL).delay(wait))
}

/// `e` shown only once its wait is long enough to notice.
pub(crate) fn shown(e: El, t: &Tokens) -> El {
    after(e, SHOW_AFTER, t)
}

/// `e` faded in from the frame it mounts: content arriving where its
/// place already stood, so it never pops.
pub(crate) fn fade_in(e: El, t: &Tokens) -> El {
    after(e, 0.0, t)
}

/// The kit spinner at `size` in the dim ink, once the wait is noticeable.
/// What it means is said by its control, so it reads as nothing itself.
pub(crate) fn spinner(key: impl Into<String>, size: f32, t: &Tokens) -> El {
    let spin = Spinner::new()
        .size(size)
        .color(t.roles.text.dim.paint())
        .build(&t.kit)
        .key(key)
        .a11y_hidden();
    shown(spin, t)
}

/// Laid over what a wait will replace: the scrim, once the wait is
/// noticeable, so the old content reads as on its way out while it keeps
/// its place. It takes no pointer.
pub(crate) fn veil(key: impl Into<String>, t: &Tokens) -> El {
    let scrim = el()
        .key(key)
        .cover()
        .fill(t.roles.layer.scrim.paint())
        .inert()
        .a11y_hidden();
    shown(scrim, t)
}

#[cfg(test)]
mod tests;
