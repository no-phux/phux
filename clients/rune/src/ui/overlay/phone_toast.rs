//! Phone notices stay inside the terminal stage, never behind the composer:
//! the front notice at the stage's top, the shared card. While the focused
//! pane asks, the notice and the question stand above the terminal instead
//! (the phone stage's question), so neither covers the prompt it asks about.
use crate::ui::{CloseAt, close_button};
use phux_design::State;
use rune::{El, ScrollSpec, col, el, row, text};
use rune_kit::ToastRegion;
use rune_kit::toast_stack::ToastEntry;

use super::stack::toast_hover;
use super::{EXTENTS, named_machine, notice_card, notice_role, notice_text};
use crate::desk::{Desk, Notice, NoticeKind, UNDO};
use crate::host_color::dot;
use crate::mobile::Control;
use crate::ui::phone::{close_button as glass_close, glass_capsule, native_glass};
use crate::ui::tokens::{Paint, Tokens, Voice};
use crate::ui::{badge, pressable};

/// Whether the notice is the system's Liquid Glass: on the native host
/// where glass may draw, below the large text sizes (where the words need
/// every line the scrolling card gives them), until a tap opens it.
fn glassy(desk: &Desk, t: &Tokens) -> bool {
    native_glass(desk, t) && !t.large_text() && !desk.toasts().pinned()
}

/// The notice as Liquid Glass `UIKit` draws: its headline over one line
/// of its words, a glass ✕ beside it and its offer as a glass capsule
/// below. Glass must own its words, so Rune keeps empty labelled boxes
/// where they sit. A tap on the words opens the full card, timer held.
fn glass(desk: &Desk, entry: &ToastEntry<Notice>, t: &Tokens) -> El {
    let s = &t.space;
    let notice = &entry.options;
    let id = entry.id;
    let (dark, ink) = (t.dark(), t.roles.text.text.paint());
    let headline = notice.headline();
    let detail = notice.detail().map(|_| notice.text.clone());
    let name = detail
        .as_ref()
        .map_or_else(|| headline.to_owned(), |text| format!("{headline}. {text}"));
    let words = Control {
        title: Some(headline.to_owned()),
        subtitle: detail.map(|text| (text, t.roles.text.dim.paint())),
        leading: true,
        badge: (notice.kind == NoticeKind::Error).then(|| t.roles.status.failed.paint()),
        ..Control::glass("toast-glass", &name, "chevron.down", dark, ink)
    };
    let words = glass_capsule(desk, s.touch_min + s.s3, words, t)
        .grow(1.0)
        .min_w(0.0)
        .role(notice_role(notice))
        .on_press(|d: &mut Desk| d.pin_toasts());
    let close = glass_close(desk, "toast-close", "Dismiss", t)
        .on_press(move |d: &mut Desk| d.dismiss_toast(id));
    let offer = notice.action.map(|(label, _)| {
        let offer = Control {
            title: Some(label.to_owned()),
            ..Control::glass("toast-offer", label, "", dark, ink)
        };
        glass_capsule(desk, s.touch_min, offer, t)
            .w_full()
            .role("button")
            .on_press(move |d: &mut Desk| d.take_offer_of(id))
    });
    toast_column(t)
        .gap(s.s2)
        .child(
            row()
                .w_full()
                .gap(s.s2)
                .items_center()
                .child(words)
                .child(close),
        )
        .children(offer)
}

/// A close's Undo, or a word of news ("Copied"): one small glass pill,
/// "↺ Tab closed", clear of all but the top row, that leaves on its own.
/// A tap undoes the close, or puts the word away.
fn pill(desk: &Desk, entry: &ToastEntry<Notice>, undo: bool, t: &Tokens) -> El {
    let s = &t.space;
    let id = entry.id;
    let said = entry.options.text.clone();
    let (name, symbol) = if undo {
        (format!("{said}. {UNDO}"), "arrow.uturn.backward")
    } else {
        (said.clone(), "checkmark")
    };
    let pill = Control {
        title: Some(said.clone()),
        ..Control::glass(
            if undo { "toast-undo" } else { "toast-pill" },
            &name,
            symbol,
            t.dark(),
            t.roles.text.text.paint(),
        )
    };
    // Glass draws the words; an unseen copy gives the pill their width.
    let room = row()
        .h_full()
        .px(s.s4)
        .gap(s.s2)
        .items_center()
        .a11y_hidden()
        .child(el().size(t.icon.size.md, t.icon.size.md))
        .child(
            text(said)
                .font(t.phone.label.medium())
                .color(rune::Color::TRANSPARENT),
        );
    let pill = glass_capsule(desk, s.touch_min, pill, t)
        .child(room)
        .role(if undo {
            "button"
        } else {
            notice_role(&entry.options)
        })
        .on_press(move |d: &mut Desk| {
            if undo {
                d.take_offer_of(id);
            } else {
                d.dismiss_toast(id);
            }
        });
    toast_column(t).items_center().child(pill)
}

/// A word of news with nothing more to read or do: a pill, not a card.
fn brief(notice: &Notice) -> bool {
    notice.kind == NoticeKind::Info
        && notice.action.is_none()
        && notice.detail().is_none()
        && notice.text.chars().count() <= 32
}

/// The front notice, if any, over the stage's top. One readable notice at
/// a time on a phone, even while a touch pauses its timer; dismiss and
/// offer still advance the same unmodified queue. While the focused pane
/// asks, the notice stands over the question instead ([`front`]).
pub(super) fn view(desk: &Desk, t: &Tokens) -> Option<El> {
    if crate::ui::inbox::asking(desk) {
        return None;
    }
    let s = &t.space;
    let toast = front(desk, t)?;
    let stack = col()
        .key("toast-stack")
        .w_full()
        .shrink()
        .min_h(0.0)
        .gap(s.s2)
        .items_center()
        .token_motion(t.motion.list.enter)
        .child(toast);
    // Both vertical pins provide the bound through the shrinking columns.
    // This empty region has no handlers: the terminal below a short toast
    // keeps its gestures.
    Some(ToastRegion::new().toast(stack).build(&t.kit).pin(
        Some(s.s3),
        Some(s.s3),
        Some(s.s3),
        Some(s.s3),
    ))
}

/// The front notice as a member of a column: over the stage's top, or
/// over the focused pane's question above the terminal (the phone stage's question).
pub(in crate::ui) fn front(desk: &Desk, t: &Tokens) -> Option<El> {
    let entry = (!desk.inbox.open)
        .then(|| desk.toasts().front())
        .flatten()?;
    Some(entry_slot(
        format!("toast-entry-{}", entry.id),
        toast(desk, entry, t),
    ))
}

/// A member's place in the stack, shrinking so a long one scrolls.
fn entry_slot(key: String, card: El) -> El {
    col()
        .key(key)
        .w_full()
        .shrink()
        .min_h(0.0)
        .items_center()
        .child(card)
}

fn toast(desk: &Desk, entry: &ToastEntry<Notice>, t: &Tokens) -> El {
    let undo = entry.options.action.is_some_and(|(label, _)| label == UNDO);
    let small = undo || brief(&entry.options);
    match glassy(desk, t) {
        true if small => pill(desk, entry, undo, t),
        true => glass(desk, entry, t),
        false if small && drawn_pill_fits(desk, t) => drawn_pill(entry, undo, t),
        false => card(desk, entry, t),
    }
}

/// Rune's own host (Android) has no glass, so Rune draws the pill itself,
/// below the large text sizes and until a tap opens the notice, as glass.
fn drawn_pill_fits(desk: &Desk, t: &Tokens) -> bool {
    desk.rune_hosted() && !t.large_text() && !desk.toasts().pinned()
}

/// [`pill`] as Rune draws it: the same small capsule, opaque, clear of
/// all but the terminal's top row while a close can still be undone.
fn drawn_pill(entry: &ToastEntry<Notice>, undo: bool, t: &Tokens) -> El {
    let s = &t.space;
    let id = entry.id;
    let said = entry.options.text.clone();
    let (key, name, icon) = if undo {
        (
            "toast-undo",
            format!("{said}. {UNDO}"),
            &crate::ui::icons::UNDO,
        )
    } else {
        ("toast-pill", said.clone(), &crate::ui::icons::CHECK)
    };
    let ink = t.roles.text.text.paint();
    let pill = pressable(key, t)
        .role(if undo {
            "button"
        } else {
            notice_role(&entry.options)
        })
        .label(name)
        .focusable(true)
        .h(s.touch_min)
        .px(s.s4)
        .center()
        .radius(t.radius.full)
        .fill(t.roles.layer.raised.paint())
        .border(s.hairline, t.roles.border.muted.paint())
        .on_press(move |d: &mut Desk| {
            if undo {
                d.take_offer_of(id);
            } else {
                d.dismiss_toast(id);
            }
        })
        .child(
            row()
                .gap(s.s2)
                .items_center()
                .child(rune::icon(icon, t.icon.size.md).color(ink).a11y_hidden())
                .child(text(said).font(t.phone.label.medium()).color(ink)),
        );
    toast_column(t).items_center().child(pill)
}

fn notice_font(t: &Tokens) -> rune::TextStyle {
    // At accessibility sizes the caption also scales. Its shorter lines
    // leave the offer in view beside the drawn keyboard on compact phones.
    if t.large_text() {
        t.phone.caption
    } else {
        t.phone.label
    }
}

/// A short message centres beside Dismiss; a long one keeps Dismiss at
/// the top of the scroller, within reach on the first screen.
fn words(notice: &Notice, t: &Tokens) -> El {
    col()
        .grow(1.0)
        .min_w(0.0)
        .min_h(t.space.touch_min)
        .center()
        .child(
            notice_text(notice, t)
                .font(notice_font(t))
                .color(t.roles.text.text.paint())
                .w_full()
                .wrap_anywhere(),
        )
}

fn card(desk: &Desk, entry: &ToastEntry<Notice>, t: &Tokens) -> El {
    let s = &t.space;
    let notice = &entry.options;
    let id = entry.id;
    let ground = t.roles.layer.overlay.paint();
    let close = close_button(
        "toast-close",
        "Dismiss",
        CloseAt::Touch,
        t,
        move |d: &mut Desk| d.dismiss_toast(id),
    );
    let body = row()
        .w_full()
        .items_start()
        .gap(s.s2)
        .children(named_machine(desk, &notice.text).map(|host| {
            dot(host, s.s2, ground)
                .key("toast-machine")
                .mt((s.touch_min - s.s2) / 2.0)
        }))
        .children((notice.kind == NoticeKind::Error).then(|| {
            badge::mark(t, State::Failed, t.icon.size.sm)
                .key("toast-error")
                .mt((s.touch_min - t.icon.size.sm) / 2.0)
                .a11y_hidden()
        }))
        .child(words(notice, t))
        .child(close);
    // Scroll the whole reading surface: at AX5 an offer can itself be
    // several lines tall. No fixed footer may squeeze its text or leave
    // only a fragment of the action above the composer.
    let contents = col()
        .key("toast-words")
        .w_full()
        .min_h(0.0)
        .shrink()
        .padding(s.s2)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .scroll_edge_fade(s.s1)
        .scroll_margin(s.s2)
        .preserve_focus_on_press(true)
        // A tap on an opened glass toast's words lets it go back to glass.
        .on_background_press(|d: &mut Desk| {
            if d.toasts().pinned() {
                d.pin_toasts();
            }
        })
        .on_hover_change(toast_hover)
        .child(body);
    let contents = match notice.action {
        Some((label, _)) => contents
            .child(
                pressable("toast-offer", t)
                    .role("button")
                    .label(label)
                    .focusable(true)
                    .w_full()
                    .mt(s.s2)
                    .min_h(s.touch_min)
                    .px(s.s2)
                    .py(s.s1)
                    .radius(t.radius.sm)
                    .continuous_corners()
                    .center()
                    .fill(t.roles.layer.raised.paint())
                    .border(s.hairline, t.roles.border.control.paint())
                    .on_press(move |d: &mut Desk| d.take_offer_of(id))
                    .child(
                        text(label)
                            .font(notice_font(t).semibold())
                            .color(t.roles.accent.accent_text.paint())
                            .align(rune::Align::Center)
                            .w_full()
                            .min_w(0.0)
                            .wrap_anywhere(),
                    ),
            )
            // Scroll padding alone does not provide content past the last
            // action. Keep its outward keyboard ring inside the viewport.
            .child(el().h(s.s2)),
        None => contents,
    };
    let card = toast_column(t).min_h(0.0).shrink().child(contents);
    notice_card::dress(card, true, notice.kind == NoticeKind::Error, t)
}

/// Glass and card share a width and a short entrance from the top.
fn toast_column(t: &Tokens) -> El {
    col()
        .key("toast")
        .w_full()
        .max_w(EXTENTS.toast_w)
        .transition(crate::ui::motion::phone_toast(t))
}
