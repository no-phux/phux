//! The card the focused pane's agent asks with: the question, answerable
//! in place, a member of the one notification stack (`overlay::stack`).

use phux_protocol::ids::ResourceId;
use rune::{El, text};

use super::{chips, header, held_reply, mark_icon, words_font};
use crate::activity::{Ask, Mark};
use crate::desk::Desk;
use crate::inbox;
use crate::ui::overlay::notice_card;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Button, CloseAt, MOD, Size, close_button};
use rune_kit::ButtonVariant;

/// The question the focused pane's agent is asking, while neither find nor
/// the inbox covers it, and while that pane holds the keyboard (not a
/// switch's held picture of the last host's).
fn shown(desk: &Desk) -> Option<(ResourceId, Ask)> {
    if desk.connection.find.is_some() || desk.inbox.open || desk.held_switch().is_some() {
        return None;
    }
    let (id, _) = desk.keyboard()?;
    let pane = desk.connection.topology.as_ref()?.pane(id)?;
    let ask = inbox::question(pane, &desk.activities).or_else(|| desk.inbox.questions.ask(id))?;
    // Put away with its close, until the agent asks something else.
    let key = inbox::Key::Terminal(id.clone(), Some(ask.id.clone()));
    (!desk.item_dismissed(&key)).then(|| (id.clone(), ask))
}

/// Whether the focused pane's question card shows.
pub(crate) fn asking(desk: &Desk) -> bool {
    shown(desk).is_some()
}

/// Whether a field of the question card shown for `id` has the keyboard:
/// then the pane's terminal yields its IME to the answer being typed.
pub(crate) fn ask_editing(desk: &Desk, id: &ResourceId) -> bool {
    shown(desk).is_some_and(|(terminal, ask)| {
        &terminal == id && !ask.typed() && desk.inbox.questions.field_focused(id, &ask.id)
    })
}

/// The focused pane's agent is asking: its question, keyed `ask-{id}`,
/// answerable with a click, and the terminal it is about. On a phone it
/// scrolls within the stack, independent of the terminal.
pub(crate) fn ask_card(desk: &Desk, p: &Tokens) -> Option<(ResourceId, El)> {
    let t = p;
    let (id, ask) = shown(desk)?;
    let phone = desk.phone.is_some();
    let busy = desk.answering(&id);
    let who = desk
        .activities
        .agent_name(&id)
        .unwrap_or("Question")
        .to_owned();
    let hint = ask_hint(busy, &ask, phone);
    let close = dismiss(&id, &ask, phone, t);
    let mut card = if phone {
        // The phone's header wraps its name and hint rather than cut them.
        notice_card::Card::new(
            format!("ask-{id}"),
            header(Mark::Blocked, who, hint, busy, phone, t),
            close,
        )
    } else {
        let spinner =
            busy.then(|| crate::ui::delay::indicator(t.icon.size.sm, t.roles.text.dim.paint(), t));
        let hint = notice_card::detail(hint, t).truncate().shrink().min_w(0.0);
        let mut card =
            notice_card::Card::new(format!("ask-{id}"), notice_card::title(who, t), close);
        card.lead.push(mark_icon(Mark::Blocked, t));
        card.trail.extend(spinner.into_iter().chain([hint]));
        card
    };
    card.body.push(
        text(ask.text.clone())
            .font(words_font(t, phone))
            .color(t.roles.text.text.paint())
            .wrap(),
    );
    card.body.extend(answers(desk, &id, &ask, t));
    let session = desk
        .connection
        .topology
        .as_ref()
        .and_then(|top| top.pane(&id));
    let session = session.map_or("", |pane| pane.session_name.as_str());
    card.body.extend(open_surface(&ask, session, phone, t));
    card.body.extend(held_reply(desk, &id, t));
    let card = notice_card::card(card, phone, false, t)
        .role("group")
        .label("Agent question")
        .busy(busy);
    if !phone {
        return Some((id, card));
    }
    let card = card
        .shrink()
        .min_h(0.0)
        .scroll(rune::ScrollSpec {
            stick_bottom: false,
        })
        // Keep background and text presses here, so Rune can pan this
        // scroll viewport.
        .on_background_press(|_: &mut Desk| {});
    Some((id, card))
}

/// The question card's close, keyed `ask-dismiss-{id}`: it puts the
/// question away, as the inbox's clear does, until the agent asks again.
/// A whole touch target on a phone.
fn dismiss(id: &ResourceId, ask: &Ask, phone: bool, t: &Tokens) -> El {
    let place = if phone { CloseAt::Touch } else { CloseAt::Card };
    let key = inbox::Key::Terminal(id.clone(), Some(ask.id.clone()));
    let close = close_button(
        format!("ask-dismiss-{id}"),
        "Dismiss",
        place,
        t,
        move |d: &mut Desk| {
            d.dismiss_item(&key);
        },
    );
    // A phone's keyboard stays with the terminal while a chip's answer is
    // on its way: the ✕ must not catch the focus the busy chips let go.
    if phone { close.focusable(false) } else { close }
}

/// What answers it: an ACP ask's controls, or a typed ask's suggestions.
fn answers(desk: &Desk, id: &ResourceId, ask: &Ask, t: &Tokens) -> Option<El> {
    if !ask.typed() {
        return Some(crate::ui::questions::panel(desk, id, ask, t));
    }
    let phone = desk.phone.is_some();
    (!ask.suggestions.is_empty() && ask.answerable())
        .then(|| chips(id, ask, false, desk.answering(id), phone, t))
}

/// "Open screen", keyed `ask-surface-{id}`: shows the screen the agent asks
/// the person to use (`phux ask --surface`), as picking a pane does. `None`
/// for a plain question.
pub(super) fn open_surface(ask: &Ask, session: &str, phone: bool, t: &Tokens) -> Option<El> {
    let surface = ask.surface.clone()?;
    let session = session.to_owned();
    let size = Size::LARGE.touch(phone);
    let button = Button::new(
        format!("ask-surface-{surface}"),
        "Open screen",
        ButtonVariant::Outline,
        size,
    );
    Some(button.build(t).on_press(move |d: &mut Desk| {
        d.close_inbox();
        d.show(&surface, &session);
    }))
}

fn ask_hint(busy: bool, ask: &Ask, phone: bool) -> String {
    match (busy, ask.typed(), phone) {
        (true, _, _) => "sending…".to_owned(),
        _ if ask.typed() && !ask.answerable() => "Answer in this pane".to_owned(),
        (false, true, true) => "Reply in Inbox".to_owned(),
        (false, true, false) => format!("{MOD}I to reply"),
        (false, false, _) => "Answer below".to_owned(),
    }
}
