//! The chrome the galaxy shows over its scene, on the window's tokens:
//! the close button and the `esc` chip in the titlebar band. Each chip
//! floats over illustration, so it is opaque: the overlay layer at the
//! floating tier (the glass fallback), never a scene colour.

use rune::{El, el, text};

use super::tokens::{Paint, Tier, Tokens};
use super::{icon_press, icons, keycap, pressable};
use crate::desk::Desk;

#[cfg(test)]
mod tests;

/// An opaque chip floating over the scene.
fn chip(t: &Tokens, e: El) -> El {
    let e = e
        .fill(t.roles.layer.overlay.paint())
        .border(t.space.hairline, t.roles.border.base.paint());
    t.elevate(e, Tier::Floating)
}

/// The view's close button: the one icon button, on a chip so it reads
/// over the scene.
pub(crate) fn close(t: &Tokens, key: &str, close: fn(&mut Desk)) -> El {
    chip(t, el().radius(t.radius.full).center()).child(icon_press(
        &icons::CLOSE,
        "Close",
        format!("{key}-close"),
        t,
        close,
    ))
}

/// A key cap, top right in the titlebar band clear of the view's own
/// chrome: `esc` closes this.
pub(crate) fn esc_chip(t: &Tokens, close: fn(&mut Desk), right: f32) -> El {
    let s = t.space;
    let top = (s.titlebar_h - s.pointer_min) / 2.0;
    chip(
        t,
        pressable("playground-esc", t)
            .pin(None, Some(top), Some(s.s4 + right), None)
            .min_h(s.pointer_min)
            .pl(s.s1)
            .pr(s.s2)
            .gap(s.s1)
            .items_center()
            .radius(t.radius.sm)
            .continuous_corners(),
    )
    .label("Close, Escape")
    .on_press(close)
    .child(keycap("esc", t))
    .child(
        text("close")
            .font(t.ty.caption)
            .color(t.roles.text.dim.paint())
            .a11y_hidden(),
    )
}
