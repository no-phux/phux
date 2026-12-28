//! The bar a held action waits in, and the question it asks.

use crate::ui::controls::Surface;
use phux_config::open_url::WebLink;
use phux_protocol::ids::ResourceId;
use rune_kit::{Button, ButtonVariant};

use crate::desk::local_forward::Open;
use crate::ui::tokens::layout::OVERLAY;

use super::*;

mod question;
#[cfg(test)]
pub(in crate::ui) use question::Names;
use question::On;
pub(in crate::ui) use question::{Question, question};

/// A terminal as the person knows it: its name as the sidebar shows it
/// (`cargo test`), its address added only when another pane shares that
/// name (`build (@4)`), and the address alone when nothing names it. A
/// prompt that ends a terminal or hands it the clipboard says which one.
pub(super) fn called(desk: &Desk, id: &ResourceId) -> String {
    let Some(name) = desk.pane_called(id) else {
        return id.to_string();
    };
    let panes = desk
        .connection
        .topology
        .as_ref()
        .map(|t| t.panes.as_slice());
    let twin = panes.unwrap_or_default().iter().any(|pane| {
        &pane.terminal_id != id && desk.pane_called(&pane.terminal_id).as_deref() == Some(&name)
    });
    if twin { format!("{name} ({id})") } else { name }
}

/// The link that a question is about.
fn link_of(pending: &Pending) -> Option<&WebLink> {
    match pending {
        Pending::OpenUrl(asked) => Some(&asked.link),
        #[cfg(feature = "line2")]
        Pending::Visit(link) => Some(link),
        _ => None,
    }
}

/// What opening it forwards first, in words.
fn forwards(pending: &Pending) -> Option<String> {
    let Pending::OpenUrl(asked) = pending else {
        return None;
    };
    let open = asked.forwards()?;
    let (port, machine) = (open.port(), &asked.machine);
    Some(match open {
        Open::Link(_) => {
            format!("It is on port {port} of {machine}: opening it forwards that port here.")
        }
        Open::SignIn { .. } => format!(
            "It comes back to port {port} on this computer: opening it forwards that \
             port from {machine} first."
        ),
    })
}

/// A link that is asked about: its site, then all of it, scrolling in its
/// own box so the site never leaves the screen, and where a sign-in comes
/// back to.
fn link(link: &WebLink, note: Option<String>, t: &Tokens) -> El {
    let color = t.roles.text.text.paint();
    let words = |words: String, font| text(words).font(font).color(color);
    col()
        .w_full()
        .gap(t.space.s1)
        .child(
            words(link.host().to_owned(), t.ty.label.semibold())
                .wrap_anywhere()
                .w_full()
                .key("open-url-site"),
        )
        .child(
            col()
                .w_full()
                .max_h(OVERLAY.link_h)
                .min_h(0.0)
                .scroll(rune::ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    words(link.as_str().to_owned(), t.ty.label)
                        .wrap_anywhere()
                        .w_full()
                        .key("open-url-link"),
                ),
        )
        .children(note.map(|note| words(note, t.ty.label).wrap().w_full()))
}

/// The pane ids (`@N`) in `message`, set as machine nouns:
/// the mono face, so `@4` reads as an address, not a word.
fn pane_ids(message: &str) -> Vec<rune::Span> {
    let mut spans = Vec::new();
    for (at, _) in message.match_indices('@') {
        let digits = message[at + 1..]
            .chars()
            .take_while(char::is_ascii_digit)
            .count();
        if digits > 0 {
            spans.push(rune::Span::new(at, at + 1 + digits).mono());
        }
    }
    spans
}

/// Whether confirming `pending` ends something: the destructive verbs
/// (Close, Close session) draw as the danger button.
pub(super) const fn destructive(pending: &Pending) -> bool {
    matches!(
        pending,
        Pending::Close(_)
            | Pending::CloseTab(_)
            | Pending::CloseTabs(_)
            | Pending::ClosePanes(_)
            | Pending::CloseSession(..)
    )
}

/// The action waiting on Return or Escape. It is the floating bar that
/// a thumb reaches.
pub(crate) fn confirm_bar(desk: &Desk, p: &Tokens) -> Option<El> {
    question_bar(desk, p)
}

/// The question's words and its two buttons. Cancel is outlined and the
/// verb the view's one primary action, or the danger button when it ends
/// something; declining is a link's primary action.
fn parts(desk: &Desk, pending: &Pending, t: &Tokens) -> (El, El, El) {
    let Question { title, body, verb } = question(pending, true, &On(desk));
    let is_link = link_of(pending).is_some();
    let cancel = if is_link { "Don't open" } else { "Cancel" };
    let (verb_look, cancel_look) = if destructive(pending) {
        (t.danger_button(), ButtonVariant::Outline)
    } else if is_link {
        (ButtonVariant::Outline, ButtonVariant::Submit)
    } else {
        (ButtonVariant::Submit, ButtonVariant::Outline)
    };
    let cancel = Button::new(cancel)
        .variant(cancel_look)
        .on_press(Desk::cancel_pending)
        .build(&t.kit)
        .key("confirm-cancel");
    let ok = Button::new(verb)
        .variant(verb_look)
        .on_press(Desk::confirm_pending_tx)
        .build(&t.kit)
        .key("confirm-ok");
    // The question in bold over what doing it ends, as a Mac alert puts
    // its message over its informative text.
    let words = |words: String, font, ink: rune::Color| {
        let ids = pane_ids(&words);
        rune::rich(words, ids).font(font).color(ink).wrap().w_full()
    };
    let r = &t.roles.text;
    let message = col()
        .min_w(0.0)
        .gap(t.space.s1)
        .child(words(title, t.ty.label.semibold(), r.text.paint()).key("confirm-title"))
        .children(body.map(|body| words(body, t.ty.label, r.dim.paint()).key("confirm-body")));
    (message, touchable(cancel, t), touchable(ok, t))
}

/// [`confirm_bar`] as a bar, wherever its parent puts it (a popup's box, a
/// phone's stage): an opaque floating surface (it is past the blur
/// budget), its words beside its buttons.
pub(in crate::ui) fn question_bar(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    let s = &t.space;
    let pending = desk.pending.as_ref()?;
    let (message, cancel, ok) = parts(desk, pending, t);
    let message = match link_of(pending) {
        None => message,
        Some(asked) => {
            col()
                .gap(s.s1)
                .child(message.w_full())
                .child(link(asked, forwards(pending), t))
        }
    };
    let message = message.grow(1.0).min_w(0.0);
    let surface = row()
        .key("confirm-bar")
        .on_drag(keep_from_pane)
        .pin(Some(0.0), Some(0.0), Some(0.0), None)
        .px(s.card_inset)
        .py(s.s2)
        .gap(s.s2)
        .items_center()
        .continuous_corners()
        .transition(crate::ui::motion::family::bar(t))
        .child(message)
        .child(cancel)
        .child(ok);
    Some(Surface::bar(t).dress(surface, t))
}
