//! The chief of staff's composer: a sheet holding a field the dictation
//! app pastes into, what the last send's receipt said, and the keys.

use rune::{El, col, text, text_input};

use super::overlay::EXTENTS;
use super::tokens::{Paint, SheetWidth, Tokens};
use super::{Field, Sheet, error_line};
use crate::desk::Desk;

/// The composer as a glass sheet in the palette's column.
pub(super) fn view(desk: &Desk, p: &Tokens) -> El {
    let t = p;
    let r = &t.roles;
    let chief = &desk.chief;
    let name = desk
        .chief_session()
        .unwrap_or(crate::desk::chief::DEFAULT_SESSION);
    let held = chief.sending();
    let ink = if held { r.text.faint } else { r.text.text };
    let mut field = text_input(&chief.draft, t.ty.lead)
        .key("chief-draft")
        .label("Message for the chief of staff")
        .grow(1.0)
        .min_h(EXTENTS.chief_field_h)
        .color(ink.paint())
        .placeholder("Speak or type what needs doing…", r.text.faint.paint())
        .disabled(held);
    if !held {
        field = field
            .on_edit(|d: &mut Desk| &mut d.chief.draft)
            .on_submit(|d: &mut Desk, _| d.send_chief());
    }
    let shell = Field {
        fill: None,
        touch: false,
        enabled: !held,
    };
    let status = chief.status.as_ref().map(|status| {
        text(status.clone())
            .key("chief-status")
            .font(t.ty.caption)
            .color(r.text.dim.paint())
            .wrap()
            .role("status")
    });
    let error = (chief.error.as_ref())
        .map(|error| error_line(error.clone(), t.ty.caption, t).key("chief-error"));
    let body = col()
        .w_full()
        .gap(t.space.s2)
        .child(shell.shell(t).child(field))
        .children(status)
        .children(error);
    let session = text(format!("session ‘{name}’ · typed ACP prompt"))
        .font(t.ty.caption)
        .color(r.text.dim.paint());
    Sheet::new(
        "chief",
        "Chief of staff",
        SheetWidth::Column,
        Desk::close_chief,
    )
    .glass()
    .aside(session)
    .hints(vec![("↩", "send"), ("⇧↩", "new line"), ("esc", "close")])
    .build(desk, body, t)
}

#[cfg(test)]
mod tests;
