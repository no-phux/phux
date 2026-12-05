//! The bottom action a navigation page keeps under the thumb: Sessions'
//! New session, Terminal actions' Close. Native Liquid Glass on the iOS
//! host and an opaque raised capsule elsewhere; at large text sizes a
//! wrapping card that scrolls with the list.

use rune::{Color, El, row, text};

use super::{Desk, Look, control};
use crate::mobile::Control;
use crate::ui::tokens::{Paint, Tokens, Voice};
use crate::ui::{icons, phone};

/// One dock action: what it says and shows, and what it does.
struct Dock {
    key: &'static str,
    /// The accessible name: the whole action.
    label: String,
    /// The words on the capsule.
    title: &'static str,
    icon: &'static rune::Icon,
    /// The SF Symbol the native glass control draws.
    symbol: &'static str,
    enabled: bool,
    primary: bool,
}

/// New session, or Open or create `name` while a search names one; inert
/// until a connection can run it. At large text sizes it scrolls with the list.
pub(super) fn footer(desk: &Desk, name: &str, ink: Color, large_text: bool, p: &Look) -> El {
    let (label, title) = if name.is_empty() {
        ("New session".to_owned(), "New session")
    } else {
        (format!("Open or create “{name}”"), "Open or create session")
    };
    let dock = Dock {
        key: "phone-session-new",
        label,
        title,
        icon: &icons::PLUS,
        symbol: "plus",
        // Nothing can run it until a connection can.
        enabled: desk.connection.client.is_some(),
        primary: true,
    };
    capsule(desk, &dock, ink, large_text, p, |d, _| {
        d.phone_create_session();
    })
}

/// Back to the terminal, under the thumb on a page whose Done is at the
/// top: the same dismissal as Done and a swipe down, whose way its chevron
/// points. It names where it goes, never "Close" beside Close Terminal.
pub(super) fn close(desk: &Desk, p: &Look) -> El {
    let dock = Dock {
        key: "phone-navigation-dock-close",
        label: "Back to terminal".to_owned(),
        title: "Back to terminal",
        icon: &icons::CHEVRON,
        symbol: "chevron.down",
        enabled: true,
        primary: false,
    };
    let large_text = p.large_text();
    let ink = p.roles.text.text.paint();
    capsule(desk, &dock, ink, large_text, p, |d, tx| {
        d.close_phone_navigation();
        tx.blur();
    })
}

fn capsule(
    desk: &Desk,
    dock: &Dock,
    ink: Color,
    large_text: bool,
    p: &Look,
    action: impl Fn(&mut Desk, &mut rune::Tx) + Clone + 'static,
) -> El {
    // A disabled action's words take the faint ink as well as being inert.
    let words = if dock.enabled {
        ink
    } else {
        p.roles.text.faint.paint()
    };
    let capsule = control(dock.key, &dock.label, p, action)
        .px(p.space.s4)
        .center()
        .radius(p.radius.full);
    let label = content(dock, words, p);
    let capsule = if !large_text && phone::native_glass(desk, p) {
        let control = Control {
            title: Some(dock.title.to_owned()),
            enabled: dock.enabled,
            ..Control::glass(dock.key, &dock.label, dock.symbol, p.dark(), ink)
        };
        // Measure the label without painting it or covering the native hit box.
        phone::hosted(
            desk,
            capsule.child(label.opacity(Color::TRANSPARENT.a)),
            control,
        )
    } else {
        let capsule = if large_text {
            capsule.w_full().radius(p.radius.lg)
        } else {
            capsule
        };
        let face = phone::surface(capsule.child(label), p);
        if dock.primary && dock.enabled {
            face.fill(Tokens::stack(p.roles.wash.current, p.roles.layer.raised))
        } else {
            face
        }
    };
    if dock.enabled {
        capsule
    } else {
        capsule.inert()
    }
}

/// Rune's own glyph and title on the capsule, wrapping at large text.
fn content(dock: &Dock, ink: Color, p: &Look) -> El {
    row()
        .min_w(0.0)
        .shrink()
        .gap(p.space.s2)
        .center()
        .child(rune::icon(dock.icon, p.icon.grid).color(ink).a11y_hidden())
        .child(
            text(dock.title)
                .key(format!("{}-label", dock.key))
                .font(p.phone.label.medium())
                .color(ink)
                .wrap()
                .min_w(0.0)
                .shrink()
                .a11y_hidden(),
        )
}
