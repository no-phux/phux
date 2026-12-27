//! The phone's floating controls: boxes Rune lays out for a native host to
//! draw (Liquid Glass on iOS), and Rune's own faces where it draws them.

use super::*;

/// `placeholder`, an empty labelled box with the control's key and size,
/// noted for the native host to draw as `control` (see
/// [`crate::mobile::Control`]). The caller keeps its press and state on
/// the box, so a native tap and Rune's accessibility press run the same
/// handler. Rune's accessibility node stays: it is not iOS `VoiceOver`'s
/// (the `UIKit` control is), so nothing is announced twice.
pub(in crate::ui) fn hosted(desk: &Desk, placeholder: El, control: crate::mobile::Control) -> El {
    if let Some(native) = desk.native.as_ref().filter(|_| desk.native_chrome()) {
        let mut controls = native.controls.borrow_mut();
        // A modal's dock and the one behind it are built alike: one control.
        if !controls.iter().any(|noted| noted.key == control.key) {
            controls.push(control);
        }
    }
    placeholder
}

/// A floating round symbol button with an optional dot (`badge`): native
/// Liquid Glass where [`native_glass`], else an opaque face with `badge`
/// drawn on its upper trailing shoulder.
pub(in crate::ui) fn floating_round(
    desk: &Desk,
    key: &str,
    name: &str,
    icon: &'static rune::Icon,
    symbol: &'static str,
    badge: Option<Color>,
    p: &Tokens,
) -> El {
    let ink = p.roles.text.text.paint();
    if !native_glass(desk, p) {
        let dot = (p.space.touch_min - p.space.s4, p.space.s2);
        let face = surface(round_target(key, name, p), p);
        return p
            .key_finish(face)
            .child(glyph(icon, p.icon.grid, ink))
            .children(badge.map(|tone| shoulder_dot(dot, p.space.s2, tone)));
    }
    let control = Control {
        badge,
        ..Control::glass(key, name, symbol, p.dark(), ink)
    };
    glass_capsule(desk, p.space.touch_min, control, p).w(p.space.touch_min)
}

/// A `size` dot of `tone` at `at` over its parent, hidden from
/// accessibility (the control's name says it).
fn shoulder_dot(at: (f32, f32), size: f32, tone: Color) -> El {
    el().absolute(at.0, at.1)
        .w(size)
        .h(size)
        .radius(size / 2.0)
        .fill(tone)
        .a11y_hidden()
}

/// A capsule `height` tall that [`hosted`] gives `control`'s Liquid Glass:
/// its box carries the control's key and name; the caller sizes its width
/// and gives it its press.
pub(in crate::ui) fn glass_capsule(desk: &Desk, height: f32, control: Control, p: &Tokens) -> El {
    let placeholder = el()
        .key(control.key.clone())
        .h(height)
        .radius(p.radius.full)
        .label(control.label.clone());
    hosted(desk, placeholder, control)
}

/// The close every phone sheet and page ends its header with, on its
/// trailing edge: one round ✕, the system's Liquid Glass on the native
/// host as the top bar's buttons are. `name` says what it closes; the
/// caller gives it its press.
pub(in crate::ui) fn close_button(desk: &Desk, key: &str, name: &str, p: &Tokens) -> El {
    floating_round(desk, key, name, &icons::CLOSE, "xmark", None, p)
}

/// Inline actions have the same hit box as floating buttons, with a quiet
/// glyph that doesn't give every row its own raised surface.
pub(in crate::ui) fn inline_button(
    desk: &Desk,
    key: &str,
    name: &str,
    icon: &'static rune::Icon,
    enabled: bool,
    p: &Tokens,
) -> El {
    let ink = if enabled {
        p.roles.text.dim
    } else {
        p.roles.text.faint
    };
    let target =
        round_target(key, name, p).child(glyph(icon, p.icon.grid, ink.paint()).a11y_hidden());
    let target = if enabled { target } else { target.inert() };
    hosted(desk, target, Control::painted(key, name, enabled))
}

/// The 44-point round target, also used on shared control faces.
pub(in crate::ui) fn round_target(key: &str, name: &str, p: &Tokens) -> El {
    touchable(
        el().key(key)
            .size(p.space.touch_min, p.space.touch_min)
            .radius(p.phone_icon_radius)
            .center(),
        p,
    )
    .label(name.to_owned())
}
