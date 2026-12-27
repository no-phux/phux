//! What an agent wants a yes for, and the two answers.

use phux_client_runtime::approvals::{Approval, Decision};
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use super::{header, held};
use crate::activity::Mark;
use crate::desk::Desk;
use crate::inbox;
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Button, MOD, Size};

/// An approval's subject: one truncated line on the desktop; on a phone,
/// wrapped, so the whole target is readable.
fn approval_subject(subject: &str, phone: bool, t: &Tokens) -> El {
    let line = text(subject.to_owned())
        .font(t.ty.mono_caption)
        .color(t.roles.text.text.paint());
    if phone {
        line.w_full().wrap()
    } else {
        line.truncate().help_when_truncated(subject)
    }
}

pub(super) fn approval_card(desk: &Desk, approval: &Approval, picked: bool, t: &Tokens) -> El {
    let phone = desk.phone.is_some();
    let r = &t.roles;
    let requester = format!("Asked by {}", inbox::approval_requester(approval));
    let by = text(requester.clone())
        .font(t.ty.caption)
        .color(r.text.dim.paint());
    let mono = t.ty.mono_caption;
    let mut body = col()
        .w_full()
        .gap(t.space.s2)
        .child(header(
            Mark::Blocked,
            inbox::approval_title(approval),
            inbox::expiry(approval),
            false,
            phone,
            t,
        ))
        .child(if phone {
            by.w_full().wrap()
        } else {
            by.truncate().help_when_truncated(requester)
        });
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
    for subject in &approval.subjects {
        body = body.child(approval_subject(subject, phone, t));
    }
    // Deny is destructive; Approve is the one primary action. A
    // phone has no chords to show, and each is a full touch target.
    let decide = |decision, label: &'static str, chord: &'static str, variant| {
        let id = approval.id.clone();
        let key = format!("decide-{label}-{id}");
        let button = Button::new(key, label, variant, Size::LARGE.touch(phone));
        let button = if picked && !phone {
            button.shortcut(format!("{MOD}{chord}"))
        } else {
            button
        };
        let button = if phone {
            button.wrapping(format!("decide-label-{label}-{id}"))
        } else {
            button
        };
        (button.build(t))
            .on_press(move |d: &mut Desk| d.decide(&id, decision))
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
            .child(decide(Decision::Deny, "Deny", "⌫", t.danger_button()))
            .child(decide(
                Decision::Approve,
                "Approve",
                "↩",
                ButtonVariant::Submit,
            )),
    )
    .children(held)
}
