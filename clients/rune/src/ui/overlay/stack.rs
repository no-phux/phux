//! The one notification stack: bottom left on a desktop (top of the stage
//! on a phone), in the kit's notifications region. Nearest the window's
//! foot are the toasts, above them the focused pane's question, above that
//! an update. Every member is the same card (`notice_card`), enters, leaves
//! and makes room for the others on the toast's slot transition, and holds
//! its place by its key; nothing else floats in a corner.

use rune::{El, Transition, col, row};
use rune_kit::toast_stack::{PEEK, ToastEntry, VISIBLE};
use rune_kit::{Button, ButtonVariant, ControlSize, ToastRegion};

use super::{EXTENTS, Glass, keep_from_pane, marked, named_machine, notice_card, notice_text};
use crate::desk::notice::ToastInput;
use crate::desk::{Desk, Notice};
use crate::host_color::dot;
use crate::ui::controls::{Edging, Ground, Surface};
use crate::ui::tokens::{Paint, Tier, Tokens};
use crate::ui::{CloseAt, close_button};

/// Every notification there is now, stacked as one (see the module). A
/// phone reads one notice at a time inside the stage (`phone_toast`), and
/// its question stands above the terminal (the phone stage's question). The inbox's
/// footer says the front toast instead while the drawer is open, and the
/// question waits in the drawer.
pub(in crate::ui) fn notices(desk: &Desk, p: &Tokens) -> Option<El> {
    let t = p;
    if desk.phone.is_some() {
        return super::phone_toast::view(desk, t);
    }
    let update = crate::ui::updates::card(desk, t);
    let ask = crate::ui::inbox::ask_card(desk, t);
    let toasts = toasts(desk, t);
    if update.is_none() && ask.is_none() && toasts.is_none() {
        return None;
    }
    let s = &t.space;
    // Each holds its slot by its key: one arriving rises in from the
    // foot, one leaving fades where it is, and the rest close up on the
    // list spring.
    // The person's corner: the toasts keep nearest the edge it names.
    let corner = desk.settings.chrome.notice_corner;
    let slot = |key: String, card: El, room: f32| {
        let slot = sided(row().key(key).w_full(), corner);
        let slot = if corner.top() {
            slot.pt(room)
        } else {
            slot.pb(room)
        };
        slot.transition(crate::ui::motion::toast(t)).child(card)
    };
    // The collapsed toasts' peeks hang over the front one's top: the member
    // just above keeps clear of them, so the toasts' own column never
    // changes height for them and a leaving toast fades where it stood.
    let room = if toasts.is_some() {
        peek_room(desk)
    } else {
        0.0
    };
    let (update_room, ask_room) = if ask.is_some() {
        (0.0, room)
    } else {
        (room, 0.0)
    };
    // Held to the stage's foot: a member joining or leaving above never
    // moves those below it, inside the stack or on screen.
    let update = update.map(|card| slot("notice-update".into(), card, update_room));
    let ask = ask.map(|(id, card)| slot(format!("notice-ask-{id}"), card, ask_room));
    let stack = col()
        .key("notice-stack")
        .w_full()
        .h_full()
        .gap(s.s2)
        .token_motion(t.motion.list.enter);
    let stack = if corner.top() {
        (stack.justify_start().children(toasts).children(ask)).children(update)
    } else {
        (stack.justify_end().children(update).children(ask)).children(toasts)
    };
    // The region spans the stage but has no handlers of its own: the
    // terminal around the cards keeps its pointer.
    let region = ToastRegion::new().toast(stack).build(&t.kit).pin(
        Some(s.s3),
        Some(s.s3),
        Some(s.s3),
        Some(s.s3),
    );
    Some(region)
}

/// The toasts, clear of the live pill. Each leads with a brief headline
/// over one line of detail. Collapsed, the front one shows with up to two
/// more peeking behind it; the pointer over the toasts, or a click that
/// pins them, opens every one of up to [`VISIBLE`] at its own height,
/// detail and all, newest nearest the edge, growing up on the list spring.
/// Timers pause while they are open (`Desk::toasts`).
fn toasts(desk: &Desk, t: &Tokens) -> Option<El> {
    if desk.inbox.open {
        return None;
    }
    let toasts = desk.toasts();
    let front = toasts.front()?;
    let s = &t.space;
    let open = toasts.expanded();
    let shown: Vec<_> = if open {
        toasts.entries().iter().rev().take(VISIBLE).collect()
    } else {
        vec![front]
    };
    let behind = toasts.entries().len() - 1;
    // Newest nearest the edge the stack keeps to.
    // Each toast holds its place by its id, so a new one rises over the
    // one it replaces and an expired one leaves as itself; the rest close
    // up on the list spring.
    let corner = desk.settings.chrome.notice_corner;
    // Newest first; a stack at the foot lists them the other way up.
    let shown: Vec<_> = if corner.top() {
        shown
    } else {
        shown.into_iter().rev().collect()
    };
    let lines = shown.into_iter().map(|entry| {
        let front = entry.id == front.id;
        let card = toast_card(desk, entry, front, open, t);
        let card = if front && !open {
            peeked(card, behind, corner.top(), t)
        } else {
            card
        };
        sided(
            row().key(format!("toast-slot-{}", entry.id)).w_full(),
            corner,
        )
        .transition(crate::ui::motion::toast(t))
        .child(card)
    });
    Some(
        col()
            .key("toast-stack")
            .w_full()
            .gap(s.s2)
            .token_motion(t.motion.list.enter)
            .on_hover_change(toast_hover)
            .children(lines),
    )
}

/// `slot` holding its card to the side of the panes `corner` names.
fn sided(slot: El, corner: phux_config_core::rune::NoticeCorner) -> El {
    if corner.right() {
        slot.justify_end()
    } else {
        slot
    }
}

/// How far the collapsed toasts' peeks reach over the front one.
fn peek_room(desk: &Desk) -> f32 {
    let toasts = desk.toasts();
    if toasts.expanded() {
        return 0.0;
    }
    let behind = toasts.entries().len().saturating_sub(1);
    behind.min(VISIBLE - 1) as f32 * PEEK
}

pub(super) fn toast_hover(desk: &mut Desk, inside: bool, tx: &mut rune::Tx) {
    let input = if inside {
        ToastInput::PointerOver
    } else {
        ToastInput::PointerLeft
    };
    desk.toast_input(input, tx);
}

/// The front toast of a collapsed stack with `behind` more under it: up
/// to two glass edges peek over its top, each a step higher and narrower,
/// so the stack reads as a stack before the pointer opens it. They are
/// glass's tint without a blur of their own; the front one's frosts them.
fn peeked(card: El, behind: usize, below: bool, t: &Tokens) -> El {
    let s = &t.space;
    let r = t.radius.md;
    let overlay = t.roles.layer.overlay;
    let tint = (t.glass(Glass::Toast, overlay)).map_or_else(|| overlay.paint(), |(_, tint)| tint);
    let peeks = (1..=behind.min(VISIBLE - 1)).rev().map(|k| {
        let k32 = k as f32;
        let inset = k32 * s.s3;
        let peek = rune::el()
            .key(format!("toast-peek-{k}"))
            .pin(
                Some(inset),
                (!below).then_some(-k32 * PEEK),
                Some(inset),
                below.then_some(-k32 * PEEK),
            )
            .h(r * 2.0)
            .transition(crate::ui::motion::fade(t))
            .inert()
            .a11y_hidden();
        Surface::new(Tier::Floating)
            .radius(r)
            .ground(Ground::Fill(tint))
            .edge(Edging::Sheen)
            .dress(peek, t)
    });
    // Sized by the card alone: the peeks hang outside its box.
    row()
        .key("toast-front")
        .w_full()
        .max_w(EXTENTS.toast_w)
        .children(peeks)
        .child(card)
}

/// One toast: an error's mark, the machine's dot when it names one, its
/// headline over its detail, its offer and its close. Collapsed, the
/// detail is one line; open, it wraps whole. A click pins the stack open,
/// or lets it go. The front toast keeps the plain keys (`toast`,
/// `toast-offer`, `toast-close`); those behind it add their id.
fn toast_card(desk: &Desk, entry: &ToastEntry<Notice>, front: bool, open: bool, t: &Tokens) -> El {
    let notice = &entry.options;
    let id = entry.id;
    let s = &t.space;
    let key = |base: &str| {
        if front {
            base.to_owned()
        } else {
            format!("{base}-{id}")
        }
    };
    let ground = t.roles.layer.overlay;
    // An offer a chord also reaches shows that chord's keycaps.
    let chord = (notice.chord).and_then(|c| desk.features.keys.chords(c).into_iter().next());
    let offer = notice.action.map(|(label, _)| {
        chord
            .map_or_else(
                || Button::new(label),
                |c| Button::new(label).shortcut(c).show_shortcut(),
            )
            .variant(ButtonVariant::Ghost)
            .control_size(ControlSize::Small)
            .on_press(move |d: &mut Desk| d.take_offer_of(id))
            .build(&t.kit)
            .key(key("toast-offer"))
    });
    let close = close_button(
        key("toast-close"),
        "Dismiss",
        CloseAt::Card,
        t,
        move |d: &mut Desk| d.dismiss_toast(id),
    );
    let dot = named_machine(desk, &notice.text).map(|host| dot(host, s.s2, ground.paint()));
    let toast = notice_card::header(dot, toast_words(notice, open, t), offer.into_iter().chain([close]), t)
        .key(key("toast"))
        .on_drag(keep_from_pane)
        .on_press(|d: &mut Desk| d.pin_toasts())
        .cursor(rune::Cursor::Pointer)
        .help(if desk.toasts().pinned() {
            "Click to let go"
        } else {
            "Click to keep open"
        })
        .max_w(EXTENTS.toast_w)
        .min_h(s.row_h + s.s2)
        .pl(s.s3)
        .pr(s.s1)
        .py(s.s2)
        // Its slot moves it; becoming the front swaps only its keys.
        .transition(Transition::none());
    notice_card::dress(toast, false, false, t)
}

/// A toast's headline over its detail, an error's mark beside them (never
/// colour alone). The headline is the voice, so a reader hears the words
/// instead: the detail carries the announcement, or the headline when the
/// words are brief enough to be their own.
fn toast_words(notice: &Notice, open: bool, t: &Tokens) -> El {
    let headline = notice_card::title(notice.headline().to_owned(), t);
    let words = match notice.detail() {
        Some(_) => {
            let detail = notice_text(notice, t).color(t.roles.text.dim.paint());
            let detail = if open {
                detail
            } else {
                detail.max_lines(1).truncate()
            };
            col().min_w(0.0).child(headline.a11y_hidden()).child(detail)
        }
        None => col().min_w(0.0).child(headline.role("status")),
    };
    marked(notice, words, t.icon.size.md, t)
}
