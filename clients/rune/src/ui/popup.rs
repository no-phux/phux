//! The popup's box: a scrim, the command line with a close button, and its
//! terminal drawn as any pane is. Until its first frame the box holds that
//! pane's card, empty, at its size; the frame fades in on it, and the box
//! says it is opening only once that takes long enough to notice.

use crate::ui::controls::{Edging, Surface};
use crate::ui::tokens::Voice;
use crate::ui::{CloseAt, close_button};
use rune::{El, col, el, row, text};

use super::overlay::EXTENTS;
use super::tokens::Paint;
use super::{Tokens, delay, panes, status, terminal_padding};
use crate::desk::Desk;

/// The pane's card before its first frame: the ground and padding the grid
/// will have, and no words until the wait is long enough to notice. Laid
/// out, it starts the command at the size the grid will have.
fn opening(desk: &Desk, t: &Tokens) -> El {
    let pad = terminal_padding(desk);
    let flush = desk.flush() || desk.bare_chromeless() || desk.quick.is_some();
    let lit = if flush {
        panes::Lit::Flush
    } else {
        panes::Lit::Resting
    };
    let ground = t.roles.layer.ground.paint();
    let said = text("Opening…")
        .key("popup-opening-words")
        .font(t.ty.caption)
        .color(t.roles.text.dim.paint())
        .role("status");
    let body = el()
        .key("popup-opening")
        .w_full()
        .h_full()
        .padding(pad)
        .center()
        .on_layout(move |d: &mut Desk, [_, _, w, h]| {
            d.popup_laid_out([w - 2.0 * pad, h - 2.0 * pad]);
        })
        .child(delay::shown(said, &desk.waits, t));
    panes::card(body, ground, lit, t)
}

/// A command's popup: its terminal in a box over the window, with the
/// question bar inside it when the command asks.
pub(super) fn view(desk: &Desk, t: &Tokens) -> Option<El> {
    let p = t;
    let s = &t.space;
    let r = &t.roles;
    let command = desk.connection.popup.command()?;
    let body = match desk.connection.popup.terminal() {
        Some(id) if desk.popup_ready() => delay::fade_in(panes::pane(desk, id, false, p), t),
        _ => opening(desk, t),
    };
    let header = row()
        .w_full()
        .min_h(s.row_h + s.s1)
        // The command line starts on the grid's column, one inset in from
        // the panel's edge, so the header and the terminal below read as
        // one surface.
        .pl(terminal_padding(desk))
        .pr(s.s1)
        .gap(s.s2)
        .items_center()
        .child(
            text(command.to_owned())
                .key("popup-command")
                .font(t.ty.mono.regular())
                .color(r.text.text.paint())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
                // A command cut to the box's width shows in full on hover.
                .help_when_truncated(command.to_owned()),
        )
        .child(close_button(
            "popup-close",
            "Close",
            CloseAt::Card,
            t,
            Desk::dismiss_popup,
        ));
    let share = EXTENTS.popup_share;
    let panel = col()
        .key("popup")
        .w_frac(share)
        .grow(share)
        .min_h(0.0)
        .transition(super::motion::family::dialog(t))
        .child(header)
        .child(
            el().grow(1.0)
                .w_full()
                .min_h(0.0)
                .child(body)
                .children(status::question_bar(desk, p)),
        );
    // Its terminal reaches the panel's inside edge, so the edge is drawn
    // outside it rather than over the pane.
    let panel = Surface::dialog(t, desk.phone.is_some())
        .edge(Edging::Outline)
        .dress(panel, t);
    let margin = || el().grow((1.0 - share) / 2.0);
    Some(
        // Escape is the command's: only the button and the chord close.
        super::controls::held(
            desk,
            "popup-modal",
            col().key("popup-scrim").items_center(),
            [margin(), panel, margin()],
            "Popup",
            None::<fn(&mut Desk)>,
            t,
        ),
    )
}
