//! The bar a held action waits in, and the question it asks.

use crate::ui::controls::{Cover, Edging, Ground, Surface};
use phux_protocol::ids::ResourceId;
use rune::el;
use rune_kit::{Button, ButtonVariant};

use crate::desk::local_forward::Open;
use crate::ui::tokens::layout::OVERLAY;
use crate::ui::tokens::{GlassSurface, SheetWidth};

use super::*;

/// What a held action would do, and the word for doing it. The key that
/// does it is drawn beside the word as its keycap ([`keys`]), never spelt
/// into it. `touch` has no keys, so its clipboard question names none.
/// `called` names a terminal.
pub(super) fn question(
    pending: &Pending,
    touch: bool,
    called: &dyn Fn(&ResourceId) -> String,
) -> (String, &'static str) {
    match pending {
        Pending::Mirror(source, target) => (
            format!(
                "Start {} mirror of {target:?} in a new producer terminal? {} Read-only; no browser/app input or process migration.",
                source.verb(),
                source.prerequisites()
            ),
            "Start",
        ),
        Pending::Paste(_, held) => {
            let lines = held.lines().count().max(1);
            let plural = if lines == 1 { "" } else { "s" };
            (
                format!(
                    "This paste has {lines} line{plural} and would run as typed commands. Paste anyway?"
                ),
                "Paste",
            )
        }
        Pending::SendDraft(owner) => (
            format!(
                "Send this draft to {}? Line breaks may run as separate commands.",
                called(owner.terminal())
            ),
            "Send draft",
        ),
        Pending::Close(terminal) => (
            format!("Close {}? Anything running in it ends.", called(terminal)),
            "Close",
        ),
        Pending::CloseTab(terminals) if terminals.len() == 1 => (
            "Close this tab? Anything running in it ends.".to_owned(),
            "Close",
        ),
        Pending::CloseTab(terminals) => (
            format!(
                "Close this tab and its {} terminals? Anything running in them ends.",
                terminals.len()
            ),
            "Close",
        ),
        Pending::CloseTabs(tabs) => (
            format!("Close {} tabs? Anything running in them ends.", tabs.len()),
            "Close",
        ),
        Pending::ClosePanes(panes) if panes.len() == 1 => (
            "Close the other pane? Anything running in it ends.".to_owned(),
            "Close",
        ),
        Pending::ClosePanes(panes) => (
            format!(
                "Close the other {} panes? Anything running in them ends.",
                panes.len()
            ),
            "Close",
        ),
        Pending::ClipboardRead(terminal, _) => (
            format!(
                "{} wants to read your clipboard.{}",
                called(terminal),
                if touch {
                    ""
                } else {
                    " A allows this pane until reconnect."
                }
            ),
            "Allow once",
        ),
        Pending::ClipboardWrite(terminal, text) => (
            format!(
                "{} wants to set your clipboard ({} characters).",
                called(terminal),
                text.chars().count()
            ),
            "Allow",
        ),
        // Its pane by address: a title is the program's to write.
        Pending::OpenUrl(asked) => (
            format!(
                "{} on {} asks to open this link here:",
                asked.terminal, asked.machine
            ),
            "Open",
        ),
        Pending::SshSign(text) => (text.clone(), "Sign"),
        Pending::CloseSession(_, name) => (
            format!("End session {name} and everything running in it?"),
            "End session",
        ),
    }
}

/// The keys that confirm and decline `pending`, as accelerators the kit
/// draws as keycap glyphs beside each button's word (`↩`, `⎋`, `⌘↩`):
/// Return and Escape, except that a link opens with O and Return declines
/// it, and a signature takes the signing chord.
pub(super) const fn keys(pending: &Pending) -> (&'static str, &'static str) {
    match pending {
        Pending::OpenUrl(_) => ("o", "return"),
        Pending::SshSign(_) if cfg!(target_os = "macos") => ("cmd+return", "escape"),
        Pending::SshSign(_) => ("ctrl+shift+return", "escape"),
        _ => ("return", "escape"),
    }
}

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

/// The link a pane asks to open: its site, then all of it, scrolling in its
/// own box so the site never leaves the screen, and where a sign-in comes
/// back to.
fn link(asked: &crate::desk::open_url::Asked, t: &Tokens) -> El {
    let ink = t.roles.text.text.paint();
    let note = asked.forwards().map(|open| {
        let (port, machine) = (open.port(), &asked.machine);
        match open {
            Open::Link(_) => {
                format!("It is on port {port} of {machine}: opening it forwards that port here.")
            }
            Open::SignIn { .. } => format!(
                "It comes back to port {port} on this machine: opening it forwards that \
                 port from {machine} first."
            ),
        }
    });
    let words = |words: String, font| text(words).font(font).color(ink);
    col()
        .w_full()
        .gap(t.space.s1)
        .child(
            words(asked.link.host().to_owned(), t.ty.label.semibold())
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
                    words(asked.link.as_str().to_owned(), t.ty.label)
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
/// (Close, End session) draw as the danger button.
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

/// The action waiting on Return or Escape. On a desktop it is a sheet that
/// drops from the stage's top edge over a scrim, as a Mac window's sheet
/// does: the terminals under it step back instead of showing through
/// beside its words, and asking never resizes them. A phone keeps the
/// floating bar its thumb reaches.
pub(crate) fn confirm_bar(desk: &Desk, p: &Tokens) -> Option<El> {
    // A popup covers this place and asks in its own box.
    if desk.connection.popup.command().is_some() {
        return None;
    }
    if desk.phone.is_some() {
        return question_bar(desk, p);
    }
    let t = p;
    let card = question_card(desk, t)?;
    // The card pops in as every other modal does, over a scrim: siblings
    // in a holder that fades as a modal's scrim does (`motion::modal`),
    // the scrim riding it and the card scaling up inside it.
    let sheet = row()
        .key("confirm-sheet")
        // It arrives as nothing, so the card plays its own entrance.
        .transition(rune::Transition::none())
        .w_full()
        .items_start()
        .justify_center()
        .px(t.space.s4)
        .child(
            card.key("confirm-bar")
                .w_full()
                .max_w(SheetWidth::Compact.max())
                .transition(t.enter()),
        );
    let scrim = t
        .frosted_scrim(el().key("confirm-scrim").cover())
        .transition(crate::ui::motion::fade(t))
        // The scrim takes the press and the wheel: nothing under a
        // question is touched until it is answered.
        .on_drag(keep_from_pane)
        .on_wheel(|_: &mut Desk, _, _| true);
    Some(
        el().key("confirm")
            .cover()
            .transition(crate::ui::motion::modal(t))
            .child(scrim)
            .child(sheet),
    )
}

/// The question as a sheet's card: the words over their buttons, the
/// buttons on the trailing edge, the verb last, each with its keycap.
fn question_card(desk: &Desk, t: &Tokens) -> Option<El> {
    let s = &t.space;
    let pending = desk.pending.as_ref()?;
    let (message, asked, cancel, ok) = parts(desk, pending, t);
    let message = match asked {
        None => message.w_full(),
        Some(asked) => col()
            .w_full()
            .gap(s.s1)
            .child(message.w_full())
            .child(link(asked, t)),
    };
    let card = col()
        .on_drag(keep_from_pane)
        .padding(s.sheet_pad)
        .gap(s.s4)
        .continuous_corners()
        .child(message)
        .child(
            row()
                .w_full()
                .gap(s.s2)
                .items_center()
                .justify_end()
                .child(cancel)
                .child(ok),
        );
    Some(
        Surface::new(Tier::Overlay)
            .edge(Edging::Sheen)
            .radius(t.radius.lg)
            .ground(Ground::glass(
                GlassSurface::Overlay,
                t.roles.layer.overlay,
                desk.phone.is_some(),
            ))
            .dress(card, t),
    )
}

/// The question's words and its two buttons. Cancel is outlined and the
/// verb the view's one primary action, or the danger button when it ends
/// something; declining is a link's primary action. A keyboard sees each
/// button's key as a keycap beside its word; a phone has none to show.
fn parts<'a>(
    desk: &Desk,
    pending: &'a Pending,
    t: &Tokens,
) -> (El, Option<&'a crate::desk::open_url::Asked>, El, El) {
    let touch = desk.phone.is_some();
    let (message, verb) = question(pending, touch, &|id| called(desk, id));
    let asked = match pending {
        Pending::OpenUrl(asked) => Some(&**asked),
        _ => None,
    };
    let cancel = if asked.is_some() {
        "Don't open"
    } else {
        "Cancel"
    };
    let (verb_look, cancel_look) = if destructive(pending) {
        (t.danger_button(), ButtonVariant::Outline)
    } else if asked.is_some() {
        (ButtonVariant::Outline, ButtonVariant::Submit)
    } else {
        (ButtonVariant::Submit, ButtonVariant::Outline)
    };
    let (ok_key, cancel_key) = keys(pending);
    let keyed = |button: Button, key: &'static str| {
        if touch {
            button
        } else {
            button.shortcut(key).show_shortcut()
        }
    };
    let cancel = keyed(Button::new(cancel).variant(cancel_look), cancel_key)
        .on_press(Desk::cancel_pending)
        .build(&t.kit)
        .key("confirm-cancel");
    let ok = keyed(Button::new(verb).variant(verb_look), ok_key)
        .on_press_tx(Desk::confirm_pending_tx)
        .build(&t.kit)
        .key("confirm-ok");
    let message = rune::rich(message.clone(), pane_ids(&message))
        .font(t.ty.label)
        .color(t.roles.text.text.paint())
        .wrap();
    (message, asked, touchable(cancel, t), touchable(ok, t))
}

/// [`confirm_bar`] as a bar, wherever its parent puts it (a popup's box, a
/// phone's stage): an opaque floating surface (it is past the blur
/// budget), its words beside its buttons.
pub(in crate::ui) fn question_bar(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    let s = &t.space;
    let pending = desk.pending.as_ref()?;
    let (message, asked, cancel, ok) = parts(desk, pending, t);
    let message = match asked {
        None => message,
        Some(asked) => col()
            .gap(s.s1)
            .child(message.w_full())
            .child(link(asked, t)),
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
        .transition(crate::ui::motion::fade(t))
        .child(message)
        .child(cancel)
        .child(ok);
    Some(
        Surface::new(Tier::Floating)
            .radius(t.radius.lg)
            .ground(Ground::glass(
                GlassSurface::Floating,
                t.roles.layer.raised,
                desk.phone.is_some(),
            ))
            .edge(Edging::Sheen)
            .dress(surface, t),
    )
}
