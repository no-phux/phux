//! The stage while the window waits for its first picture: one element
//! that says more as the wait lasts and never moves its title. Nothing at
//! first (`WaitStep::Quiet`); then what it is doing, fading in; then that
//! it is taking longer than usual, in a line kept for it from the start;
//! then a way out, in room kept for it too. When the picture comes it
//! fades out over it, from whatever it said last.

use rune::{El, col, el, row, text};

use super::super::controls::grown;
use super::super::motion::{Fade, faded};
use super::super::{Paint, icons};
use super::{Act, Tokens, Voice, stage_actions};
use crate::desk::Desk;
use crate::desk::link::{Standing, WaitStep};
use crate::ui::tokens::layout::STATUS;

/// The wait's title: the phone says what it opens by the Sessions
/// loader's word.
const fn title(desk: &Desk) -> &'static str {
    if desk.phone.is_some() {
        "Opening phux…"
    } else {
        "Opening workspace…"
    }
}

/// What it says once it has taken longer than a healthy wait.
const SLOW: &str = "Taking longer than usual…";

/// Which of the wait's parts play a fade, and which. The whole wait's own
/// coming and going is its stage's (`status::stage_wait`).
struct Fades<'a> {
    detail: Option<&'a Fade>,
    offer: Option<&'a Fade>,
}

/// The wait as it stands on the stage: the ground alone until it is due,
/// then each step's part fading in where room was kept for it.
pub(super) fn shown(desk: &Desk, standing: &Standing, t: &Tokens) -> El {
    let stage = &desk.link.stage;
    let step = stage.step;
    if step == WaitStep::Quiet {
        return el();
    }
    let fade = Some(&stage.fade);
    let fades = Fades {
        detail: fade.filter(|_| step == WaitStep::Slow && stage.first < step),
        offer: fade.filter(|_| step == WaitStep::Offer && stage.first < step),
    };
    face(desk, &stage_actions(desk, standing), step, &fades, t)
}

/// The wait the first picture replaces, as it last stood, until gone.
pub(super) fn leaving(desk: &Desk, t: &Tokens) -> Option<El> {
    let (_, step, _) = desk.link.stage.leaving.as_ref()?;
    let none = Fades {
        detail: None,
        offer: None,
    };
    let acts = stage_actions(desk, &desk.standing());
    Some(face(desk, &acts, *step, &none, t).inert().a11y_hidden())
}

fn face(desk: &Desk, acts: &[Act], step: WaitStep, fades: &Fades<'_>, t: &Tokens) -> El {
    let phone = desk.phone.is_some();
    let (lead, body) = if phone {
        (t.phone.lead, t.phone.body)
    } else {
        (t.ty.lead, t.ty.body)
    };
    let ink = t.roles.text.dim.paint();
    let symbol = if phone {
        rune::icon(&icons::PROMPT, t.icon.size.lg).color(ink)
    } else {
        // The stage has already waited through its quiet step.
        crate::ui::delay::indicator(t.icon.size.lg, ink, t).key("workspace-loader")
    };
    let heading = text(title(desk))
        .key("placeholder-title")
        .font(lead.medium())
        .color(t.roles.text.text.paint())
        .align(rune::Align::Center)
        .wrap()
        .role("status");
    // One line, kept from the start, so its words never push the title.
    let line = el().w_full().h(body.line_px());
    let detail = if step >= WaitStep::Slow {
        let words = text(SLOW)
            .key("placeholder-detail")
            .font(body)
            .color(t.roles.text.dim.paint())
            .align(rune::Align::Center)
            .truncate()
            .w_full()
            .role("status");
        line.child(fade_by(words, fades.detail, t))
    } else {
        line
    };
    col()
        .key("placeholder")
        .w_full()
        .max_w(STATUS.placeholder_w)
        .px(t.space.sheet_pad)
        .gap(t.space.s2)
        .items_center()
        .child(symbol.a11y_hidden())
        .child(heading)
        .child(detail)
        .child(offer(acts, step, fades.offer, phone, t))
}

/// Retry and the other hosts, once offered, in the room kept for them.
fn offer(acts: &[Act], step: WaitStep, fade: Option<&Fade>, phone: bool, t: &Tokens) -> El {
    let s = &t.space;
    // Room for a remedy and a way elsewhere from the start, whichever the
    // wait offers when it does: the title never moves for them.
    let rows = if phone { acts.len().max(2) } else { 1 };
    let tall = if phone {
        s.touch_min + s.s1
    } else {
        grown(t.ty.body, s.s2)
    };
    // A handful of buttons at most.
    let count = |n: usize| u8::try_from(n).map_or_else(|_| f32::from(u8::MAX), f32::from);
    let gaps = count(rows.saturating_sub(1)) * s.s2;
    let room = el()
        .w_full()
        .pt(if phone { s.s5 } else { s.icon_gap })
        .h(count(rows) * tall + gaps);
    if step < WaitStep::Offer || acts.is_empty() {
        return room;
    }
    let buttons = if phone {
        super::phone::action_stack(acts, t)
    } else {
        row()
            .w_full()
            .center()
            .gap(s.s2)
            .children(Act::prioritized(acts).map(|act| act.button(t)))
    };
    room.child(fade_by(buttons.key("placeholder-actions"), fade, t))
}

fn fade_by(e: El, fade: Option<&Fade>, t: &Tokens) -> El {
    match fade {
        Some(fade) => faded(e, fade, t.motion.press, t),
        None => e,
    }
}
