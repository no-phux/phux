//! The inbox: a drawer of everything waiting on you, answerable in place,
//! and the card the notification stack shows when the focused pane's agent
//! is asking.

use crate::ui::controls::Surface;
use phux_design::Tone;
use phux_protocol::ids::ResourceId;
use rune::{El, TextStyle, col, el, row, text};

use super::overlay::{EXTENTS, notice_words};
use super::tokens::{Paint, Tokens};
use super::{Pressable, Rule, badge, empty_state, form_type, icons, lifted};
use crate::activity::{Ask, Mark};
use crate::desk::{Desk, NoticeKind};
use crate::inbox::{self, Item, Waiting};
pub(super) use approval::approval_card;

mod approval;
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
const fn words_font(t: &Tokens) -> TextStyle {
    t.ty.body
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

/// One suggested answer, wrapping in a full-width target. Pending answers
/// remain visible.
fn chip(terminal: &ResourceId, question: &str, answer: &str, busy: bool, t: &Tokens) -> El {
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
    let chip = chip.w_full().min_h(s.touch_min).py(s.s1).child(
        text(answer.to_owned())
            .w_full()
            .font(t.ty.body)
            .color(ink.paint())
            .wrap()
            .a11y_hidden(),
    );
    if busy {
        return chip.disabled(true);
    }
    chip.fill(r.wash.hover.paint())
        .pressable(t)
        .focusable(true)
        .on_press(move |d: &mut Desk| d.answer(&terminal, &question, &send))
}

fn chips(terminal: &ResourceId, ask: &Ask, busy: bool, t: &Tokens) -> El {
    let line = col();
    let mut line = line.w_full().gap(t.space.icon_gap);
    for answer in &ask.suggestions {
        line = line.child(chip(terminal, &ask.id, answer, busy, t));
    }
    line
}

/// A card's top line: the mark, who, and the state word with its age. A
/// send in flight shows the kit spinner beside its word. On a phone the
/// word sits beside the name ([`phone::header`]).
fn header(mark: Mark, title: String, detail: &str, busy: bool, t: &Tokens) -> El {
    let r = &t.roles;
    let icon = mark_icon(mark, t);
    let spinner = busy.then(|| super::delay::indicator(t.icon.size.sm, r.text.dim.paint(), t));
    phone::header(icon, title, detail, spinner, t)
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
fn waiting_head(waiting: &Waiting, busy: bool, t: &Tokens) -> El {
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
        &format!("{word}{background}{age}"),
        busy,
        t,
    );
    row()
        .w_full()
        .gap(t.space.s2)
        .items_center()
        .child(head.grow(1.0).min_w(0.0))
}

/// Where a waiting pane is, wrapping on a phone and clipping with help on the desktop.
fn place_line(waiting: &Waiting, t: &Tokens) -> El {
    let place = place(waiting);
    let line = text(place)
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint());
    line.w_full().wrap()
}

fn waiting_card(desk: &Desk, waiting: &Waiting, t: &Tokens) -> El {
    let busy = desk.answering(&waiting.terminal);
    let mut body = col()
        .busy(busy)
        .w_full()
        .gap(t.space.s2)
        .child(waiting_head(waiting, busy, t))
        .child(place_line(waiting, t));
    let Some(ask) = &waiting.ask else {
        let hint = (waiting.mark == Mark::Blocked).then(|| {
            text("Waiting on you in its pane.")
                .font(words_font(t))
                .color(t.roles.text.text.paint())
                .wrap()
        });
        return body.children(hint).children(recap::lines(waiting, t));
    };
    body = body.child(
        text(ask.text.clone())
            .font(words_font(t))
            .color(t.roles.text.text.paint())
            .wrap(),
    );
    body = body.children(inline::open_surface(ask, &waiting.session, t));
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
        body = body.child(chips(&waiting.terminal, ask, busy, t));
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
        Item::Approval(approval) => approval_card(desk, approval, t),
        Item::Terminal(waiting) => waiting_card(desk, waiting, t),
    };
    let row = el()
        .key(item_key(item))
        // Whole when it comes: it glides open on the list spring.
        .arrives_whole()
        .w_full()
        .py(t.space.s3);
    // A phone's row is its card's, its content on the card's inset; a
    // desktop's is a rounded row of the list.
    let row = row.px(t.space.s4);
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
const fn page_inset() -> f32 {
    crate::ui::tokens::phone::page_margin()
}

/// What the empty Inbox says lands in it, on every form.
const EMPTY_DETAIL: &str = "Questions, approvals and finished agents land here.";

mod footer;
use footer::footer;
/// The items, each under a rule: they grow in and close out, the rest
/// sliding to fill the gap.
fn item_list(desk: &Desk, items: &[Item], picked: Option<usize>, t: &Tokens) -> El {
    let rows = (items.iter().enumerate())
        .map(|(index, item)| item_row(desk, item, index, Some(index) == picked, t))
        .collect();
    phone::list(items, rows, t)
}

/// The drawer, on the trailing edge: it slides in on the drawer spring,
/// fading up, and back out the same way. A phone's is a sheet that rises
/// whole and lowers again, its header `top` points down ([`phone::sheet`]).
pub(super) fn view(desk: &Desk, p: &Tokens, top: f32) -> El {
    #[cfg(feature = "line2")]
    if let Some(sheet) = phone::over_two(desk, top, p) {
        return sheet;
    }
    let t = p;
    let s = &t.space;
    let items = desk.inbox_items();
    let picked = desk.picked_index(&items);
    let inset = page_inset();
    let rule = |key: String, inset| Rule::Muted.inset(inset, t).key(key);
    let list = item_list(desk, &items, picked, t);
    let centred = items.is_empty();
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
    let reply = reply::phone_reply(desk, &items, picked, t);
    let footer = footer(desk, t);
    let drawer = col()
        .key("inbox")
        // The phone form is narrower than the drawer.
        .w_full()
        .max_w(EXTENTS.drawer_w)
        .h_full();
    let drawer = drawer
        .child(title(desk, items.len(), t))
        .child(if centred {
            el().key("inbox-scroll")
                .w_full()
                .grow(1.0)
                .min_h(0.0)
                .center()
                .pb(s.s12)
                .child(empty())
        } else {
            phone::swiped(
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
            )
        })
        .children(
            (reply.is_some() || footer.is_some())
                .then(|| rule("inbox-footer-rule".to_owned(), inset)),
        )
        .children(reply)
        .children(footer);
    // A phone's Inbox is a sheet ([`phone::sheet`]).
    phone::sheet(desk, drawer, top, t)
}

#[cfg(test)]
mod tests;
