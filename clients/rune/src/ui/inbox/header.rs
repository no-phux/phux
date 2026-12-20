//! The Inbox's header: its title and count, and on a phone the round close
//! every sheet ends its header with and an answer's receipt.

use rune::{El, row, text};

use crate::desk::{Desk, NoticeKind};
use crate::ui::phone::{navigation::page_header, sheet::below_grabber};
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Level, heading};

/// The drawer's title and count. A phone has no Escape key, so it also
/// shows Close, a full touch target that dismisses as Escape does.
pub(super) fn title(desk: &Desk, count: usize, t: &Tokens) -> El {
    let s = &t.space;
    let r = &t.roles;
    // A phone's title is every sheet's, in the phone's own type.
    let heading = crate::ui::questions::retirement_target(
        heading(Level::Title, "Inbox", t.touch(), t),
        crate::ui::questions::INBOX_FOCUS,
    );
    let count = (count > 0).then(|| {
        text(count.to_string())
            .font(t.ty.readout)
            .color(r.text.dim.paint())
    });
    let phone = desk.phone.is_some();
    let clear_all = (!phone && desk.can_dismiss_any()).then(|| {
        crate::ui::Button::new(
            "inbox-clear-all",
            "Clear all",
            rune_kit::ButtonVariant::Ghost,
            crate::ui::Size::SMALL.touch(phone),
        )
        .build(t)
        .help("Clear every item but the held actions, which need a decision")
        .on_press(|d: &mut Desk| {
            d.dismiss_all();
        })
    });
    if !phone {
        return row()
            .w_full()
            .h(s.s12)
            .px(s.s4)
            .items_center()
            .gap(s.s2)
            .child(heading)
            .children(count)
            .child(rune::el().grow(1.0))
            .children(clear_all);
    }
    let close = crate::ui::phone::close_button(desk, "inbox-close", "Close Inbox", t)
        .role("button")
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| {
            // The same dismissal as Escape, including clearing the draft.
            d.close_inbox();
            tx.blur();
        });
    // Confirmations stay on the title's own line, so they never grow the
    // header or displace the question above a keyboard; errors wrap in
    // the footer.
    let receipt = desk
        .notice
        .as_ref()
        .filter(|notice| notice.kind == NoticeKind::Info)
        .map(|notice| {
            text(notice.text.clone())
                .key("inbox-receipt-status")
                .role("status")
                .font(t.ty.caption)
                .color(r.text.dim.paint())
                .grow(1.0)
                .min_w(0.0)
                .truncate()
        });
    let leading = row()
        .w_full()
        .min_w(0.0)
        .gap(s.s2)
        .items_center()
        .child(heading)
        .children(count)
        .children(receipt)
        .children(clear_all);
    // Clear of the sheet's grabber even while a typed reply hides it, so
    // the title stays put as it comes and goes.
    page_header(None, below_grabber(leading, t), close, t).key("inbox-header")
}
