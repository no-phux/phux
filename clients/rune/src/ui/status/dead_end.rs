//! The one face of every place a pane can't show: a symbol, a short title,
//! one sentence that says what happened, then one primary action and any
//! quieter ones. The raw words a failure came with wait behind Details.
//! The desktop draws it with the shared [`marked_state`]; a phone with its
//! own touch-sized stage ([`super::phone::stage`]).

use phux_design::State;
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use super::super::tokens::{MONO, layout::STATUS};
use super::super::{Paint, Size, badge, button, icons, marked_state};
use super::{Act, Tokens};
use crate::desk::Desk;
use crate::desk::link::Standing;

/// The symbol over the words: what the wait or the failure is about.
pub(super) fn glyph(standing: &Standing) -> &'static rune::Icon {
    match standing {
        Standing::Connecting(_) | Standing::Closed(_) | Standing::Unreachable(_) => {
            &icons::MACHINES
        }
        Standing::Incompatible(_) | Standing::NoCli(_) | Standing::Installing => &icons::BOLT,
        Standing::Starting
        | Standing::NoSessions
        | Standing::NoTerminals
        | Standing::Ended(_)
        | Standing::Restoring(_)
        | Standing::Opening
        | Standing::OpeningStalled => &icons::PROMPT,
    }
}

/// What a desktop stage says, before it is drawn.
pub(super) struct Stage<'a> {
    pub(super) standing: &'a Standing,
    pub(super) title: String,
    pub(super) detail: String,
    pub(super) failed: bool,
    /// The failure in its own words, when the sentence left them out.
    pub(super) details: Option<String>,
}

/// A desktop stage: the shared empty state under the standing's symbol (a
/// failure's mark when it failed), Details, anything extra, the buttons.
pub(super) fn desktop(
    desk: &Desk,
    said: Stage<'_>,
    acts: &[Act],
    extra: Option<El>,
    t: &Tokens,
) -> El {
    let symbol = if said.failed {
        badge::mark(t, State::Failed, t.icon.size.xl)
    } else {
        rune::icon(glyph(said.standing), t.icon.size.xl)
            .color(t.roles.text.faint.paint())
            .a11y_hidden()
    };
    let detail = (!said.detail.is_empty()).then_some(said.detail);
    let buttons = row()
        .w_full()
        .center()
        .flex_wrap()
        .gap(t.space.s2)
        .pt(t.space.icon_gap)
        .children(Act::prioritized(acts).map(|act| act.button(t)));
    marked_state(Some(symbol), said.title, detail, &t.ty, t)
        .key("placeholder")
        .max_w(STATUS.placeholder_w)
        .children(said.details.map(|raw| details(desk, raw, t)))
        .children(extra)
        .child(buttons)
}

/// The raw words, folded away until asked for.
fn details(desk: &Desk, raw: String, t: &Tokens) -> El {
    let open = desk.link.details_shown;
    let label = if open { "Hide details" } else { "Details" };
    let toggle = button(
        "placeholder-details-toggle",
        label,
        ButtonVariant::GhostMuted,
        Size::SMALL,
        t,
    )
    .grow(0.0)
    .expanded(open)
    .on_press(|d: &mut Desk| d.link.details_shown = !d.link.details_shown);
    col()
        .w_full()
        .max_w(STATUS.placeholder_w)
        .items_center()
        .gap(t.space.s1)
        .child(toggle)
        .children(open.then(|| {
            text(raw)
                .key("placeholder-details")
                .font(t.ty.caption.family(MONO))
                .color(t.roles.text.dim.paint())
                .align(rune::Align::Center)
                .wrap()
                .w_full()
        }))
}
