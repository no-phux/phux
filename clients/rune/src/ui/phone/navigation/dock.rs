//! The bottom action Sessions keeps under the thumb: New session, or
//! Open or create while a search names one. Native Liquid Glass on the iOS
//! host and an opaque raised capsule elsewhere; at large text sizes a
//! wrapping card that scrolls with the list.

use rune::{Color, El, row};

use super::{Desk, Look};
use crate::mobile::Control;
use crate::ui::tokens::Paint;
use crate::ui::{Button, Size, icons, phone};
use rune_kit::ButtonVariant;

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
    let large_text = p.large_text();
    let button = Button::new(
        dock.key,
        dock.title,
        ButtonVariant::Neutral,
        Size::LARGE.touch(true),
    )
    .icon(&icons::PLUS)
    .capsule()
    .disabled(!dock.enabled)
    .wrapping(format!("{}-label", dock.key));
    // The shared button reads its title; the whole action is its name.
    let capsule = button.build(p).label(dock.label.clone());
    let capsule = if large_text {
        capsule.w_full().radius(p.radius.lg)
    } else {
        capsule
    };
    if large_text || !phone::native_glass(desk, p) {
        return if dock.enabled {
            capsule.on_press(move |d: &mut Desk, tx: &mut rune::Tx| action(d, tx))
        } else {
            capsule.inert()
        };
    }
    let control = Control {
        title: Some(dock.title.to_owned()),
        enabled: dock.enabled,
        ..Control::glass(
            dock.key,
            &dock.label,
            "plus",
            p.dark(),
            p.roles.text.text.paint(),
        )
    };
    // UIKit draws the face: Rune keeps the shared button's measure, unseen,
    // inside the keyed hit target the native control sits on.
    let hit = super::control(dock.key, &dock.label, p, action)
        .px(0.0)
        .center()
        .radius(p.radius.full)
        .child(capsule.inert().opacity(Color::TRANSPARENT.a));
    let hit = if dock.enabled {
        hit
    } else {
        hit.disabled(true).focusable(false).inert()
    };
    phone::hosted(desk, hit, control)
}
