//! What an agent wants a yes for, and the two answers.

use phux_client_runtime::approvals::{Approval, Decision};
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use super::{header, held};
use crate::activity::Mark;
use crate::desk::Desk;
use crate::inbox;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Button, Size};

/// An approval's subject: one truncated line on the desktop; on a phone,
/// wrapped, so the whole target is readable.
fn approval_subject(subject: &str, t: &Tokens) -> El {
    let line = text(subject.to_owned())
        .font(t.ty.mono_caption)
        .color(t.roles.text.text.paint());
    line.w_full().wrap()
}

/// What came with the request. Its words are of whoever asks, and are shown so.
fn came_with(sent: &str, t: &Tokens) -> El {
    let ink = &t.roles.text;
    let said = text("Sent with it, in the words of who asks:")
        .font(t.ty.caption)
        .color(ink.dim.paint())
        .wrap();
    let sent = text(phux_protocol::text::plain_message(sent))
        .font(t.ty.mono_caption)
        .color(ink.text.paint())
        .wrap();
    col().w_full().gap(t.space.s1).child(said).child(sent)
}

/// Whether it was decided here and the server has not said so yet.
#[cfg(feature = "line2")]
fn is_on_its_way(desk: &Desk, approval: &Approval) -> bool {
    desk.is_deciding(&approval.id)
}

#[cfg(not(feature = "line2"))]
const fn is_on_its_way(_: &Desk, _: &Approval) -> bool {
    false
}

pub(in crate::ui) fn approval_card(desk: &Desk, approval: &Approval, t: &Tokens) -> El {
    let r = &t.roles;
    let requester = format!("Asked by {}", inbox::approval_requester(approval));
    let by = text(requester).font(t.ty.caption).color(r.text.dim.paint());
    let mono = t.ty.mono_caption;
    let mut body = col()
        .w_full()
        .gap(t.space.s2)
        .child(header(
            Mark::Blocked,
            inbox::approval_title(approval),
            &inbox::expiry(approval),
            false,
            t,
        ))
        .child(by.w_full().wrap());
    if let Some(credential) = &approval.credential {
        for detail in inbox::credential_details(approval) {
            body = body.child(
                text(detail)
                    .font(t.ty.caption)
                    .color(r.text.text.paint())
                    .wrap(),
            );
        }
        for reference in &credential.request.references {
            body = body.child(
                text(reference.clone())
                    .font(mono)
                    .color(r.text.text.paint())
                    .wrap(),
            );
        }
    }
    // The server's own words name what it is about, and its keys say no more.
    let subjects = (approval.says.is_none()).then_some(&approval.subjects);
    for subject in subjects.into_iter().flatten() {
        body = body.child(approval_subject(subject, t));
    }
    body = body.children(approval.sent.as_ref().map(|sent| came_with(sent, t)));
    let on_its_way = is_on_its_way(desk, approval);
    // Deny is destructive; Approve is the one primary action. A
    // phone has no chords to show, and each is a full touch target.
    let decide = |decision, label: &'static str, variant| {
        let id = approval.id.clone();
        let key = format!("decide-{label}-{id}");
        let button = Button::new(key, label, variant, Size::LARGE.touch(true));
        let button = button.wrapping(format!("decide-label-{label}-{id}"));
        (button.build(t))
            .on_press(move |d: &mut Desk| d.decide(&id, decision))
            .disabled(on_its_way)
            .grow(1.0)
    };
    let held = held::line(
        desk,
        |send| matches!(send, crate::desk::HeldSend::Decide { id, .. } if id == &approval.id),
        t,
    );
    body.child(
        row()
            .w_full()
            .gap(t.space.s2)
            .child(decide(Decision::Deny, "Deny", t.danger_button()))
            .child(decide(Decision::Approve, "Approve", ButtonVariant::Submit)),
    )
    .children(held)
}
