//! The popup's box: a scrim, the command line with a close button, and its
//! terminal drawn as any pane is.

use crate::ui::controls::{Edging, Ground, Surface};
use crate::ui::tokens::Voice;
use crate::ui::{CloseAt, close_button};
use rune::{El, col, el, row, text};

use super::overlay::{EXTENTS, pop};
use super::tokens::{Paint, Tier};
use super::{Tokens, panes, status, terminal_padding};
use crate::desk::Desk;

/// A command's popup: its terminal in a box over the window, with the
/// question bar inside it when the command asks.
pub(super) fn view(desk: &Desk, t: &Tokens) -> Option<El> {
    let p = t;
    let s = &t.space;
    let r = &t.roles;
    let command = desk.connection.popup.command()?;
    let pad = terminal_padding(desk);
    let body = desk.connection.popup.terminal().map_or_else(
        || {
            el().key("popup-opening")
                .w_full()
                .h_full()
                .center()
                .on_layout(move |d: &mut Desk, [_, _, w, h]| {
                    d.popup_laid_out([w - 2.0 * pad, h - 2.0 * pad]);
                })
                .child(
                    text("Opening…")
                        .font(t.ty.caption)
                        .color(r.text.dim.paint()),
                )
        },
        |id| panes::pane(desk, id, false, p),
    );
    let header = row()
        .w_full()
        .min_h(s.row_h + s.s1)
        .pl(s.s3)
        .pr(s.s1)
        .gap(s.s2)
        .items_center()
        .child(
            text(command.to_owned())
                .font(t.ty.mono.regular())
                .color(r.text.text.paint())
                .grow(1.0)
                .min_w(0.0)
                .truncate(),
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
        .transition(pop(t))
        .child(header)
        .child(
            el().grow(1.0)
                .w_full()
                .min_h(0.0)
                .child(body)
                .children(status::question_bar(desk, p)),
        );
    let panel = Surface::new(Tier::Overlay)
        .edge(Edging::Outline)
        .radius(t.radius.lg)
        .ground(Ground::Fill(r.layer.overlay.paint()))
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
            None,
            t,
        ),
    )
}
