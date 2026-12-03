//! A compact checkbox: case matching can be turned off as well as on.
use rune::{El, el, row, text};

use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Pressable, icons, rows};

pub(super) fn view(on: bool, t: &Tokens) -> El {
    let s = &t.space;
    // Keep the check on the same ground in both states. The pinned kit's
    // opaque checkbox hover replaces its checked fill, losing tick contrast.
    let square = el()
        .key("find-case-box")
        .size(t.icon.size.md, t.icon.size.md)
        .radius(t.radius.xs)
        .border(s.hairline, t.roles.border.control.paint())
        .center()
        .a11y_hidden()
        .children(on.then(|| {
            rune::icon(&icons::CHECK, t.icon.size.sm)
                .key("find-case-check")
                .color(t.roles.text.text.paint())
        }));
    let control = row()
        .key("find-case")
        .role("checkbox")
        .label("Match case")
        .checked(on)
        .help("Match case")
        .focusable(true)
        .keeps_text_selection()
        .min_h(s.row_h)
        .padding(s.s1)
        .gap(s.s1)
        .items_center()
        .radius(t.radius.sm)
        .pressable(t)
        .on_press(Desk::toggle_find_case)
        .child(square)
        .child(
            text("Aa")
                .font(t.ty.body)
                .color(t.roles.text.text.paint())
                .a11y_hidden(),
        );
    rows::inset_ring(control, t)
}
