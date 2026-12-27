//! A held answer's line, in the card it was given from: what it sends, the
//! time left before it does, and Undo (Esc on a desktop) to take it back.

use phux_client_runtime::approvals::Decision;
use phux_protocol::text::quoted;
use rune::{El, row, text};
use rune_kit::ButtonVariant;

use crate::desk::{Desk, HeldSend as Send};
use crate::ui::tokens::{Paint, Tokens};
use crate::ui::{Button, Size};

/// What the line says before its countdown.
fn sending(send: &Send) -> String {
    match send {
        Send::Reply { text, .. } => format!("Sending {}", quoted(text)),
        Send::Decide {
            decision: Decision::Approve,
            ..
        } => "Approving".to_owned(),
        Send::Decide {
            decision: Decision::Deny,
            ..
        } => "Denying".to_owned(),
        Send::Question { .. } => "Sending your answer".to_owned(),
    }
}

/// The held answer `which` picks, if one waits: keyed `answer-held`.
pub(crate) fn line(desk: &Desk, which: impl Fn(&Send) -> bool, t: &Tokens) -> Option<El> {
    let (send, left) = desk.held_answer(which)?;
    let phone = desk.phone.is_some();
    let words = format!("{} in {left:.1} s", sending(send));
    let undo = Button::new(
        "answer-undo",
        "Undo",
        ButtonVariant::Outline,
        Size::SMALL.touch(phone),
    );
    let undo = if phone { undo } else { undo.shortcut("esc") };
    Some(
        row()
            .key("answer-held")
            .w_full()
            .gap(t.space.s2)
            .items_center()
            // Before a modal Inbox's own Escape, which would close it.
            .on_escape(|d: &mut Desk, _| {
                d.undo_held_answer();
            })
            .role("status")
            .label("Answer waiting to send. Undo takes it back.")
            .child(
                text(words)
                    .font(t.ty.caption)
                    .color(t.roles.text.dim.paint())
                    .truncate()
                    .grow(1.0)
                    .min_w(0.0)
                    .a11y_hidden(),
            )
            .child(undo.build(t).on_press(|d: &mut Desk| {
                d.undo_held_answer();
            })),
    )
}
