//! The card the focused pane's agent asks with: the question, answerable
//! in place, a member of the one notification stack (`overlay::stack`).

use phux_protocol::ids::ResourceId;
use rune::{El, Transition, text};

use super::{chips, header, mark_icon, words_font};
use crate::activity::{Ask, Mark};
use crate::desk::Desk;
use crate::inbox;
use crate::ui::MOD;
use crate::ui::overlay::notice_card;
use crate::ui::tokens::{Paint, Tokens};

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
    Some((id.clone(), ask))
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
    let head = if phone {
        header(Mark::Blocked, who, hint, busy, phone, t)
    } else {
        let spinner =
            busy.then(|| crate::ui::delay::indicator(t.icon.size.sm, t.roles.text.dim.paint(), t));
        let hint = notice_card::detail(hint, t).truncate().shrink().min_w(0.0);
        notice_card::header(
            [mark_icon(Mark::Blocked, t)],
            notice_card::title(who, t),
            spinner.into_iter().chain([hint]),
            t,
        )
    };
    let words = text(ask.text.clone())
        .font(words_font(t, phone))
        .color(t.roles.text.text.paint())
        .wrap();
    let mut card = notice_card::column(format!("ask-{id}"), t)
        .gap(t.space.s2)
        .role("group")
        .label("Agent question")
        // Its slot moves it, as a toast's does.
        .transition(Transition::none())
        .child(notice_card::body(head, t))
        .child(notice_card::body(words, t))
        .children(answers(desk, &id, &ask, t).map(|answers| notice_card::body(answers, t)));
    if phone {
        card = card
            .shrink()
            .min_h(0.0)
            .scroll(rune::ScrollSpec {
                stick_bottom: false,
            })
            // Keep background and text presses here, so Rune can pan this
            // scroll viewport.
            .on_background_press(|_: &mut Desk| {});
    }
    Some((id, notice_card::dress(card, phone, false, t)))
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

fn ask_hint(busy: bool, ask: &Ask, phone: bool) -> String {
    match (busy, ask.typed(), phone) {
        (true, _, _) => "sending…".to_owned(),
        _ if ask.typed() && !ask.answerable() => "Answer in this pane".to_owned(),
        (false, true, true) => "Reply in Inbox".to_owned(),
        (false, true, false) => format!("{MOD}I to reply"),
        (false, false, _) => "Answer below".to_owned(),
    }
}
