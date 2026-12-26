//! The inbox: a drawer of everything waiting on you, answerable in place,
//! and the card the notification stack shows when the focused pane's agent
//! is asking.

use crate::ui::controls::Surface;
use crate::ui::tokens::Voice;
use phux_client_runtime::approvals::{Approval, Decision};
use phux_design::Tone;
use phux_protocol::ids::ResourceId;
use rune::{El, TextStyle, col, el, row, text};
use rune_kit::ButtonVariant;

use super::overlay::{EXTENTS, notice_words, shortcut_text};
use super::tokens::{Paint, Tokens};
use super::{
    Button, Cover, MOD, Pressable, Rule, Size, badge, empty_state, footer_hints, form_type, icons,
    lifted,
};
use super::{CloseAt, close_button};
use crate::activity::{Ask, Mark};
use crate::desk::phone::dismiss::Away;
use crate::desk::{Desk, NoticeKind};
use crate::inbox::{self, Item, Waiting};

mod header;
pub(crate) mod held;
mod inline;
mod phone;
use header::title;
mod recap;
mod reply;
pub(super) use inline::{ask_card, ask_editing, asking};

/// Under a question Rune can't send an answer to (it has no id).
const IN_ITS_PANE: &str =
    "Phux can't send an answer to this question. Open its pane and answer there.";

/// What an ask says: the label role on the desktop, the body role on a
/// phone, where it is read at arm's length.
const fn words_font(t: &Tokens, phone: bool) -> TextStyle {
    if phone { t.ty.body } else { t.ty.label }
}

/// `mark`'s vector mark and tone, colour and shape together.
fn mark_icon(mark: Mark, t: &Tokens) -> El {
    let size = t.icon.size.sm;
    mark.state().map_or_else(
        || {
            let ink = t.status.tone(Tone::Bell).ink;
            rune::icon(&icons::BELL, size).color(ink).a11y_hidden()
        },
        |state| badge::mark(t, state, size).a11y_hidden(),
    )
}

/// One suggested answer, with its shortcut while the row is picked.
/// Pending answers remain visible; phone answers wrap in a full-width target.
fn chip(
    terminal: &ResourceId,
    question: &str,
    answer: &str,
    index: Option<usize>,
    busy: bool,
    phone: bool,
    t: &Tokens,
) -> El {
    let s = &t.space;
    let r = &t.roles;
    let (terminal, question, send) = (terminal.clone(), question.to_owned(), answer.to_owned());
    let ink = if busy { r.text.faint } else { r.text.text };
    let chip = row()
        .key(format!("chip-{terminal}-{answer}"))
        .role("button")
        .label(answer.to_owned())
        .px(s.s2)
        .gap(s.icon_gap)
        .radius(t.radius.sm)
        .items_center();
    let chip = if t.increased_contrast {
        let edge = if busy {
            r.border.muted
        } else {
            r.border.control
        };
        chip.border(s.hairline, edge.paint())
    } else {
        chip
    };
    let chord = index
        .filter(|i| !phone && *i < 9)
        .map(|i| format!("{MOD}{}", i + 1));
    let chip = if phone {
        chip.w_full().min_h(s.touch_min).py(s.s1).child(
            text(answer.to_owned())
                .w_full()
                .font(t.ty.body)
                .color(ink.paint())
                .wrap()
                .a11y_hidden(),
        )
    } else {
        chip.min_h(s.pointer_min)
            .child(
                text(answer.to_owned())
                    .font(t.ty.caption)
                    .color(ink.paint())
                    .wrap()
                    .min_w(0.0)
                    .shrink()
                    .a11y_hidden(),
            )
            .children(chord.as_ref().map(|key| shortcut_text(key, t)))
    };
    if busy {
        return chip.disabled(true);
    }
    let chip = match chord {
        Some(key) => chip.shortcut_hint(key),
        None => chip,
    };
    chip.fill(r.wash.hover.paint())
        .pressable(t)
        .focusable(true)
        .on_press(move |d: &mut Desk| d.answer(&terminal, &question, &send))
}

fn chips(terminal: &ResourceId, ask: &Ask, keyed: bool, busy: bool, phone: bool, t: &Tokens) -> El {
    let line = if phone { col() } else { row().flex_wrap() };
    let mut line = line.w_full().gap(t.space.icon_gap);
    for (index, answer) in ask.suggestions.iter().enumerate() {
        line = line.child(chip(
            terminal,
            &ask.id,
            answer,
            keyed.then_some(index),
            busy,
            phone,
            t,
        ));
    }
    line
}

/// A card's top line: the mark, who, and the state word with its age. A
/// send in flight shows the kit spinner beside its word. On a phone the
/// word sits beside the name ([`phone::header`]).
fn header(mark: Mark, title: String, detail: String, busy: bool, phone: bool, t: &Tokens) -> El {
    let r = &t.roles;
    let icon = mark_icon(mark, t);
    let spinner = busy.then(|| super::delay::indicator(t.icon.size.sm, r.text.dim.paint(), t));
    if phone {
        return phone::header(icon, title, &detail, spinner, t);
    }
    let name = text(title)
        .font(t.ty.label.medium())
        .color(r.text.text.paint())
        .truncate()
        .min_w(0.0)
        .shrink();
    let detail = text(detail)
        .font(t.ty.caption)
        .color(r.text.dim.paint())
        .min_w(0.0);
    row()
        .w_full()
        .gap(t.space.s2)
        .items_center()
        .child(icon)
        .child(name)
        .child(el().grow(1.0))
        .children(spinner)
        .child(detail.shrink().truncate())
}

/// Where a waiting pane is: its machine, its label (when an agent's name
/// heads the card; without one the label already does), its session, and
/// a kind the agent's name does not already say.
fn place(waiting: &Waiting) -> String {
    let named = waiting.agent.is_some().then_some(&waiting.label);
    let kind = (waiting.kind.as_ref()).filter(|kind| Some(*kind) != waiting.agent.as_ref());
    [waiting.host.as_ref(), named, Some(&waiting.session), kind]
        .into_iter()
        .flatten()
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ")
}

/// A waiting card's header row, with the pointer's clear button on the desktop.
fn waiting_head(waiting: &Waiting, phone: bool, busy: bool, t: &Tokens) -> El {
    let who = waiting
        .agent
        .clone()
        .unwrap_or_else(|| waiting.label.clone());
    let age = waiting
        .ask
        .as_ref()
        .and_then(|ask| ask.since)
        .map_or_default(|since| format!(" · {}", inbox::waited(since)));
    let word = if busy {
        "sending…"
    } else {
        waiting.mark.word()
    };
    let background = if waiting.background {
        " · background work"
    } else {
        ""
    };
    let head = header(
        waiting.mark,
        who,
        format!("{word}{background}{age}"),
        busy,
        phone,
        t,
    );
    row()
        .w_full()
        .gap(t.space.s2)
        .items_center()
        .child(head.grow(1.0).min_w(0.0))
        .children((!phone).then(|| clear_button(waiting, t)))
}

/// Where a waiting pane is, wrapping on a phone and clipping with help on the desktop.
fn place_line(waiting: &Waiting, phone: bool, t: &Tokens) -> El {
    let place = place(waiting);
    let line = text(place.clone())
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint());
    if phone {
        line.w_full().wrap()
    } else {
        line.truncate().help_when_truncated(place)
    }
}

fn waiting_card(desk: &Desk, waiting: &Waiting, picked: bool, t: &Tokens) -> El {
    let phone = desk.phone.is_some();
    let busy = desk.answering(&waiting.terminal);
    let mut body = col()
        .busy(busy)
        .w_full()
        .gap(t.space.s2)
        .child(waiting_head(waiting, phone, busy, t))
        .child(place_line(waiting, phone, t));
    let Some(ask) = &waiting.ask else {
        let hint = (waiting.mark == Mark::Blocked).then(|| {
            text("Waiting on you in its pane.")
                .font(words_font(t, phone))
                .color(t.roles.text.text.paint())
                .wrap()
        });
        return body
            .children(hint)
            .children(recap::lines(waiting, phone, t));
    };
    body = body.child(
        text(ask.text.clone())
            .font(words_font(t, phone))
            .color(t.roles.text.text.paint())
            .wrap(),
    );
    body = body.children(inline::open_surface(ask, &waiting.session, phone, t));
    if !ask.typed() {
        let panel = super::questions::panel(desk, &waiting.terminal, ask, t);
        return body.child(panel);
    }
    if !ask.answerable() {
        return body.child(
            text(IN_ITS_PANE)
                .font(t.ty.caption)
                .color(t.roles.text.dim.paint())
                .wrap(),
        );
    }
    if !ask.suggestions.is_empty() {
        body = body.child(chips(&waiting.terminal, ask, picked, busy, phone, t));
    }
    // A phone pins the reply under the list, above the keyboard.
    if picked && !phone {
        body = body.child(reply::reply(desk, t));
    }
    body.children(held_reply(desk, &waiting.terminal, t))
}

/// The line of a reply to `terminal` that waits out its hold.
fn held_reply(desk: &Desk, terminal: &ResourceId, t: &Tokens) -> Option<El> {
    held::line(
        desk,
        |send| matches!(send, crate::desk::HeldSend::Reply { terminal: to, .. } if to == terminal),
        t,
    )
}

/// A desktop waiting row's clear: the item goes without a visit to its
/// pane (the pointer's; the keyboard clears the picked row with the deny
/// chord). A phone clears from its header's Clear all.
fn clear_button(waiting: &Waiting, t: &Tokens) -> El {
    let item = Item::Terminal(waiting.clone());
    let key = item.key();
    let name = format!("{}-clear", item_key(&item));
    close_button(name, "Clear", CloseAt::Row, t, move |d: &mut Desk| {
        d.dismiss_item(&key);
    })
}

/// An approval's subject: one truncated line on the desktop; on a phone,
/// wrapped, so the whole target is readable.
fn approval_subject(subject: &str, phone: bool, t: &Tokens) -> El {
    let line = text(subject.to_owned())
        .font(t.ty.mono_caption)
        .color(t.roles.text.text.paint());
    if phone {
        line.w_full().wrap()
    } else {
        line.truncate().help_when_truncated(subject)
    }
}

fn approval_card(desk: &Desk, approval: &Approval, picked: bool, t: &Tokens) -> El {
    let phone = desk.phone.is_some();
    let r = &t.roles;
    let requester = format!("Asked by {}", inbox::approval_requester(approval));
    let by = text(requester.clone())
        .font(t.ty.caption)
        .color(r.text.dim.paint());
    let mono = t.ty.mono_caption;
    let mut body = col()
        .w_full()
        .gap(t.space.s2)
        .child(header(
            Mark::Blocked,
            inbox::approval_title(approval),
            inbox::expiry(approval),
            false,
            phone,
            t,
        ))
        .child(if phone {
            by.w_full().wrap()
        } else {
            by.truncate().help_when_truncated(requester)
        });
    if let Some(credential) = &approval.credential {
        for detail in inbox::credential_details(approval) {
            body = body.child(
                text(detail)
                    .font(t.ty.caption)
                    .color(r.text.text.paint())
                    .wrap(),
            );
        }
        for reference in &credential.request.references {
            body = body.child(
                text(reference.clone())
                    .font(mono)
                    .color(r.text.text.paint())
                    .wrap(),
            );
        }
    }
    for subject in &approval.subjects {
        body = body.child(approval_subject(subject, phone, t));
    }
    // Deny is destructive; Approve is the one primary action. A
    // phone has no chords to show, and each is a full touch target.
    let decide = |decision, label: &'static str, chord: &'static str, variant| {
        let id = approval.id.clone();
        let key = format!("decide-{label}-{id}");
        let button = Button::new(key, label, variant, Size::LARGE.touch(phone));
        let button = if picked && !phone {
            button.shortcut(format!("{MOD}{chord}"))
        } else {
            button
        };
        let button = if phone {
            button.wrapping(format!("decide-label-{label}-{id}"))
        } else {
            button
        };
        (button.build(t))
            .on_press(move |d: &mut Desk| d.decide(&id, decision))
            .grow(1.0)
    };
    let held = held::line(
        desk,
        |send| matches!(send, crate::desk::HeldSend::Decide { id, .. } if id == &approval.id),
        t,
    );
    body.child(
        row()
            .w_full()
            .gap(t.space.s2)
            .child(decide(Decision::Deny, "Deny", "⌫", t.danger_button()))
            .child(decide(
                Decision::Approve,
                "Approve",
                "↩",
                ButtonVariant::Submit,
            )),
    )
    .children(held)
}

/// What a screen reader names an Inbox item: the agent or terminal and
/// its state (`claude, needs you`), or the approval asked for.
fn item_name(item: &Item, t: &Tokens) -> String {
    match item {
        Item::Approval(approval) => format!("{}, approval", inbox::approval_title(approval)),
        Item::Terminal(waiting) => {
            let who = waiting.agent.as_deref().unwrap_or(&waiting.label);
            super::state_marks::spoken(who, waiting.mark, t)
        }
    }
}

/// An Inbox item's element key: what it asks, never where it stands, so
/// answering one closes its gap and the rest slide up rather than
/// rewriting each other in place.
pub(crate) fn item_key(item: &Item) -> String {
    match item.key() {
        inbox::Key::Approval(id) => format!("inbox-item-approval-{id}"),
        inbox::Key::Terminal(terminal, None) => format!("inbox-item-{terminal}"),
        inbox::Key::Terminal(terminal, Some(ask)) => format!("inbox-item-{terminal}-{ask}"),
    }
}

fn item_row(desk: &Desk, item: &Item, index: usize, picked: bool, t: &Tokens) -> El {
    let body = match item {
        Item::Approval(approval) => approval_card(desk, approval, picked, t),
        Item::Terminal(waiting) => waiting_card(desk, waiting, picked, t),
    };
    let row = el()
        .key(item_key(item))
        // Whole when it comes: it glides open on the list spring.
        .arrives_whole()
        .w_full()
        .py(t.space.s3);
    // A phone's row is its card's, its content on the card's inset; a
    // desktop's is a rounded row of the list.
    let row = if desk.phone.is_some() {
        row.px(t.space.s4)
    } else {
        row.px(t.space.s2).radius(t.radius.md)
    };
    let row = if picked { lifted(row, t) } else { row };
    // One item of the list to a screen reader, named by who asks and what
    // state it is in; its buttons and chips stay reachable inside it.
    let row = row
        .role("listitem")
        .label(item_name(item, t))
        .focus_selected(picked);
    row.pressable(t)
        .on_press(move |d: &mut Desk, tx: &mut rune::Tx| d.tap_item(index, tx))
        .child(body.role("group"))
}

/// The drawer's page inset: a phone's page margin, a desktop's header inset.
const fn page_inset(phone: bool, t: &Tokens) -> f32 {
    if phone {
        crate::ui::tokens::phone::page_margin()
    } else {
        t.space.s4
    }
}

/// What the empty Inbox says lands in it, on every form.
const EMPTY_DETAIL: &str = "Questions, approvals and finished agents land here.";

mod footer;
use footer::footer;
/// The items, each under a rule: they grow in and close out, the rest
/// sliding to fill the gap.
fn item_list(desk: &Desk, items: &[Item], picked: Option<usize>, t: &Tokens) -> El {
    let s = &t.space;
    if desk.phone.is_some() {
        let rows = (items.iter().enumerate())
            .map(|(index, item)| item_row(desk, item, index, Some(index) == picked, t))
            .collect();
        return phone::list(items, rows, t);
    }
    let mut list = col()
        .key("inbox-list")
        .role("list")
        .label("Inbox")
        .w_full()
        .padding(s.s2)
        .growth(super::motion::rows(t));
    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            let rule = Rule::Muted.inset(s.s2, t);
            list = list.child(rule.key(format!("{}-rule", item_key(item))));
        }
        list = list.child(item_row(desk, item, index, Some(index) == picked, t));
    }
    list
}

/// The drawer, on the trailing edge: it slides in on the drawer spring,
/// fading up, and back out the same way. A phone's is a sheet that rises
/// whole and lowers again, its header `top` points down ([`phone::sheet`]).
pub(super) fn view(desk: &Desk, p: &Tokens, top: f32) -> El {
    #[cfg(feature = "line2")]
    if let Some(drawer) = super::phone::two::inbox::drawer(desk, p) {
        return phone::sheet(desk, drawer, top, p);
    }
    let t = p;
    let s = &t.space;
    let items = desk.inbox_items();
    let picked = desk.picked_index(&items);
    let phone = desk.phone.is_some();
    let inset = page_inset(phone, t);
    let rule = |key: String, inset| Rule::Muted.inset(inset, t).key(key);
    let mut list = item_list(desk, &items, picked, t);
    // A phone centres its empty state on the drawer; a desktop's sits atop
    // its list.
    let centred = items.is_empty() && phone;
    let empty = || {
        empty_state(
            Some(&icons::INBOX),
            "Nothing needs you",
            Some(EMPTY_DETAIL.to_owned()),
            &form_type(t.touch(), t),
            t,
        )
        .key("inbox-empty")
    };
    if items.is_empty() && !centred {
        list = list.child(empty());
    }
    let reply = reply::phone_reply(desk, &items, picked, t);
    let picked_item = picked.and_then(|index| items.get(index));
    let footer = footer(desk, picked_item, items.is_empty(), t);
    let drawer = col()
        .key("inbox")
        // The phone form is narrower than the drawer.
        .w_full()
        .max_w(EXTENTS.drawer_w)
        .h_full();
    let drawer = drawer
        .child(title(desk, items.len(), t))
        .children((!phone).then(|| rule("inbox-header-rule".to_owned(), inset)))
        .child(if centred {
            el().key("inbox-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .pb(s.s12)
                .child(empty())
        } else {
            super::phone::swipe_list(
                desk,
                col()
                    .key("inbox-scroll")
                    .w_full()
                    .grow(1.0)
                    .min_h(0.0)
                    .scroll(rune::ScrollSpec {
                        stick_bottom: false,
                    })
                    .child(list),
                Away::Inbox,
            )
        })
        .children(
            (reply.is_some() || footer.is_some())
                .then(|| rule("inbox-footer-rule".to_owned(), inset)),
        )
        .children(reply)
        .children(footer);
    // A phone's Inbox is a sheet ([`phone::sheet`]).
    if phone {
        return phone::sheet(desk, drawer, top, t);
    }
    // A desktop's slides in from its edge, rimmed.
    let drawer = Surface::drawer(t).dress(drawer.transition(super::motion::family::drawer(t)), t);
    // A desktop's drawer is the modal itself, pinned to the trailing edge,
    // with the dim behind it a sibling (`dim`): each comes and goes on its
    // own, the drawer sliding in and back out while the dim fades.
    drawer
        .pin(None, Some(0.0), Some(0.0), Some(0.0))
        .label("Inbox")
        .modal(true, Desk::close_inbox)
}

/// What a desktop's open Inbox dims the window with, behind its drawer:
/// a press on it closes the Inbox, as any press outside the drawer does.
pub(super) fn dim(t: &Tokens) -> El {
    el().key("inbox-scrim")
        .cover()
        .fill(t.roles.layer.scrim.paint())
        .transition(super::motion::family::dim(t))
        .clip_rounded(0.0)
        .a11y_hidden()
}

#[cfg(test)]
mod tests;
