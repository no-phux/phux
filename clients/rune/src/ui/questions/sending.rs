//! An answer on its way says so in the control it was sent from. Only a slow
//! agent earns a line under the question too.

use rune::{El, TextStyle, col, text};

use super::super::delay::{self, Waits};
use super::super::tokens::{Paint, Tokens};

/// What an answer on its way says in its button.
pub(super) const SENDING: &str = "Sending…";

/// The line under a question once its answer has been on its way long
/// enough to say so: dim, never in the reading ink.
pub(super) fn slow(words: &str, font: TextStyle, waits: &Waits, t: &Tokens) -> El {
    let line = col().w_full().child(
        text(words.to_owned())
            .font(font)
            .color(t.roles.text.dim.paint())
            .wrap()
            .role("status"),
    );
    delay::after(
        line.key("question-sending-slow"),
        delay::SLOW_AFTER,
        waits,
        t,
    )
}
