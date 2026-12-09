//! Acting from a notification: a held action approved or denied, an
//! agent's question answered, without bringing the window forward.

use phux_client_runtime::approvals::Decision;
use phux_protocol::ids::ResourceId;
use rune_notify::Click;

#[cfg(not(target_os = "linux"))]
use super::Alert;
use super::Target;

/// The buttons' and the text box's ids.
const APPROVE: &str = "approve";
const DENY: &str = "deny";
const REPLY: &str = "reply";

/// What a notification offers besides opening.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Actions {
    #[default]
    None,
    /// A text box answering `question` in `terminal`.
    Reply {
        terminal: ResourceId,
        question: String,
    },
    /// Approve and Deny for the held action `approval`.
    Decide { approval: String },
}

/// What a click asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Picked {
    /// Bring the window forward at `Target`.
    Open(Target),
    /// Type `text` as the answer to `question` in `terminal`.
    Answer {
        terminal: ResourceId,
        question: String,
        text: String,
    },
    /// Settle the held action `id`.
    Decide { id: String, decision: Decision },
}

/// The notification `alert` posts as, with its buttons or text box.
#[cfg(not(target_os = "linux"))]
pub(super) fn notification(alert: &Alert) -> rune_notify::Notification {
    let note = rune_notify::Notification::new(&alert.id, &alert.title).body(&alert.body);
    match alert.actions {
        Actions::None => note,
        Actions::Reply { .. } => note.reply(REPLY, "Answer…", "Send"),
        Actions::Decide { .. } => note.action(APPROVE, "Approve").action(DENY, "Deny"),
    }
}

/// What `click` on an alert leading to `target` with `actions` asks for. A
/// button the alert never offered, or an empty answer, opens it instead.
pub(super) fn picked(click: &Click, target: &Target, actions: &Actions) -> Picked {
    let open = || Picked::Open(target.clone());
    match (click.action(), actions) {
        (Some(REPLY), Actions::Reply { terminal, question }) => {
            match click.input(REPLY).map(str::trim) {
                Some(text) if !text.is_empty() => Picked::Answer {
                    terminal: terminal.clone(),
                    question: question.clone(),
                    text: text.to_owned(),
                },
                _ => open(),
            }
        }
        (Some(APPROVE), Actions::Decide { approval }) => Picked::Decide {
            id: approval.clone(),
            decision: Decision::Approve,
        },
        (Some(DENY), Actions::Decide { approval }) => Picked::Decide {
            id: approval.clone(),
            decision: Decision::Deny,
        },
        _ => open(),
    }
}
