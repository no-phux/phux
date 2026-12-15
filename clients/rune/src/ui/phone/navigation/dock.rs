//! The bottom action Sessions keeps under the thumb: New session, or
//! Open or create while a search names one. Native Liquid Glass on the iOS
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
    enabled: bool,
}

/// New session, or Open or create `name` while a search names one; inert
/// until a connection can run it. At large text sizes it scrolls with the list.
pub(super) fn footer(
    desk: &Desk,
    name: &str,
    starter: Option<crate::features::Starter>,
    p: &Look,
) -> El {
    let large_text = p.large_text();
    let (label, title) = if starter.is_some() {
        ("New session".to_owned(), "Terminal")
    } else if name.is_empty() {
        ("New session".to_owned(), "New session")
    } else {
        (format!("Open or create “{name}”"), "Open or create session")
    };
    let dock = Dock {
        key: "phone-session-new",
        label,
        title,
        // Nothing can run it until a connection can.
        enabled: desk.connection.client.is_some(),
    };
    let terminal = capsule(desk, &dock, p, |d, _| {
        d.phone_create_session();
    });
    let Some(starter) = starter else {
        return terminal;
    };
    let other = Dock {
        key: starter.key,
        label: starter.label.to_owned(),
        title: starter.title,
        enabled: starter.enabled,
    };
    let agent = capsule(desk, &other, p, move |d, _| {
        (starter.start)(d);
    });
    let pair = if large_text { rune::col() } else { row() };
    let context = rune::col()
        .w_full()
        .children(crate::features::session_actions(desk, p));
    // An unusually long folder must not push the buttons off a small phone.
    let context = if large_text {
        context
    } else {
        context
            .key("phone-session-context")
            .max_h(p.phone.caption.line_px() * 3.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
    };
    rune::col()
        .w_full()
        .items_center()
        .gap(p.space.s2)
        .child(context)
        .child(
            pair.center()
                .gap(p.space.s2)
                .child(terminal)
                .child(agent)
                .w_full(),
        )
}

fn capsule(
    desk: &Desk,
    dock: &Dock,
    p: &Look,
    action: impl Fn(&mut Desk, &mut rune::Tx) + Clone + 'static,
) -> El {
    let ink = p.roles.text.text.paint();
    let large_text = p.large_text();
    // A disabled action's words take the faint ink as well as being inert.
    let words = if dock.enabled {
        ink
    } else {
        p.roles.text.faint.paint()
    };
    let capsule = control(dock.key, &dock.label, p, action)
        .px(p.space.s3)
        .center()
        .radius(p.radius.full);
    let label = content(dock, words, p);
    let capsule = if !large_text && phone::native_glass(desk, p) {
        let control = Control {
            title: Some(dock.title.to_owned()),
            enabled: dock.enabled,
            ..Control::glass(dock.key, &dock.label, "plus", p.dark(), ink)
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
        if dock.enabled {
            face.fill(Tokens::stack(p.roles.wash.current, p.roles.layer.raised))
        } else {
            face
        }
    };
    if dock.enabled {
        capsule
    } else {
        capsule.disabled(true).focusable(false).inert()
    }
}

/// Rune's own glyph and title on the capsule, wrapping at large text.
fn content(dock: &Dock, ink: Color, p: &Look) -> El {
    row()
        .min_w(0.0)
        .shrink()
        .gap(p.space.s2)
        .center()
        .child(
            rune::icon(&icons::PLUS, p.icon.grid)
                .color(ink)
                .a11y_hidden(),
        )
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
