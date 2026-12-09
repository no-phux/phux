//! An answer on its way says so in the control it was sent from: the
//! button keeps its width and place, held, its words "Sending…", and the
//! kit spinner beside them once that takes long enough to notice. Only a
//! slow agent earns a line under the question too.

use rune::{El, TextStyle, col, el, row, text};
use rune_kit::{ButtonVariant, ControlSize};

use super::super::delay::{self, Waits};
use super::super::tokens::{Paint, Tokens};
use super::super::{Cover, grown};

/// What an answer on its way says in its button.
pub(super) const SENDING: &str = "Sending…";

/// The desktop button `key` that sent the answer, as it was (`variant`, at
/// the form's large size), held: `label`'s width kept by its unseen words,
/// "Sending…" and the spinner over them. Its accessible name says so.
pub(super) fn button(
    key: String,
    label: &str,
    variant: ButtonVariant,
    waits: &Waits,
    t: &Tokens,
) -> El {
    let gap = t.space.s1;
    let spinner = delay::spinner(format!("{key}-sending"), t.icon.size.sm, waits, t);
    let words = label.to_owned();
    let built = rune_kit::Button::new(SENDING)
        .variant(variant)
        .control_size(ControlSize::Large)
        .disabled(true)
        .label_with(move |font, ink| {
            // The label it had holds the width; what it says now sits over it.
            let held = text(words).font(font).color(rune::Color::TRANSPARENT);
            let now = row()
                .cover()
                .items_center()
                .justify_center()
                .gap(gap)
                .child(spinner)
                .child(text(SENDING).font(font).color(ink));
            el().child(held).child(now)
        })
        .build(&t.kit);
    // The form's large button grows with the text size, as `Button` does.
    built
        .key(key)
        .min_h(grown(t.ty.body, t.space.s2))
        .disabled(true)
        .label(SENDING)
}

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
