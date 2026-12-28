//! One raised surface for session creation. Rune paints the entire dock;
//! each action keeps its own native touch and accessibility target.

use rune::{El, col, el, row};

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
    let pending = desk.session_creation_pending();
    let (label, title) = if starter.is_some() && !pending {
        ("New session".to_owned(), "Terminal")
    } else {
        words(name, pending)
    };
    let dock = Dock {
        key: "phone-session-new",
        label,
        title,
        // Nothing can run it until a connection can.
        enabled: desk.connection.client.is_some()
            && !desk.phone_action_blocked(crate::keys::Shortcut::NewSession),
    };
    let terminal = button(desk, &dock, p, |d, _| {
        d.phone_create_session();
    });
    let Some(starter) = starter else {
        return surface(row().child(terminal), p);
    };
    let other = Dock {
        key: starter.key,
        label: starter.label.to_owned(),
        title: starter.title,
        enabled: starter.enabled,
    };
    let agent = button(desk, &other, p, move |d, _| {
        (starter.start)(d);
    });
    let divider = el().fill(p.roles.border.control.paint()).a11y_hidden();
    let pair = if large_text {
        col().w_full().child(terminal).child(
            el().w_full()
                .px(p.space.s3)
                .child(divider.w_full().h(p.space.hairline)),
        )
    } else {
        row()
            .items_center()
            .child(terminal)
            .child(divider.w(p.space.hairline).h(p.phone.label.line_px()))
    };
    let context = col()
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
    col()
        .w_full()
        .items_center()
        .gap(p.space.s1)
        .child(context)
        .child(surface(pair.child(agent), p))
}

/// What the button for a session is called, and what stands on it.
fn words(name: &str, pending: bool) -> (String, &'static str) {
    if pending {
        ("Opening new session".to_owned(), "Opening…")
    } else if name.is_empty() {
        ("New session".to_owned(), "New session")
    } else {
        (format!("Open or create “{name}”"), "Open or create session")
    }
}

/// The dock of a computer over protocol 2.
#[cfg(feature = "line2")]
pub(super) fn of_server(desk: &Desk, server: &crate::server::Server, name: &str, p: &Look) -> El {
    let (label, title) = words(name, server.is_making());
    let dock = Dock {
        key: "phone-session-new",
        label,
        title,
        enabled: server.is_here() && !server.is_making(),
    };
    let button = button(desk, &dock, p, |d, _| d.open_session_on_server());
    surface(row().child(button), p)
}

fn surface(group: El, p: &Look) -> El {
    let group = if p.large_text() {
        group.w_full().radius(p.radius.lg)
    } else {
        group.radius(p.radius.full)
    };
    phone::surface(group.key("phone-session-dock"), p)
}

fn button(
    desk: &Desk,
    dock: &Dock,
    p: &Look,
    action: impl Fn(&mut Desk, &mut rune::Tx) + Clone + 'static,
) -> El {
    let large_text = p.large_text();
    let button = Button::new(
        dock.key,
        dock.title,
        ButtonVariant::Ghost,
        Size::LARGE.touch(true),
    )
    .icon(&icons::PLUS)
    .capsule()
    .disabled(!dock.enabled)
    .wrapping(format!("{}-label", dock.key));
    // The shared button reads its title; the whole action is its name.
    let button = button.build(p).label(dock.label.clone());
    let button = if large_text {
        button.w_full().radius(p.radius.lg)
    } else {
        button
    };
    let button = if dock.enabled {
        super::activate(button, action)
    } else {
        button.inert()
    };
    if large_text || !phone::native_glass(desk, p) {
        return button;
    }
    let control = Control {
        title: Some(dock.title.to_owned()),
        symbol: "plus",
        ..Control::painted(dock.key, &dock.label, dock.enabled)
    };
    phone::hosted(desk, button, control)
}
