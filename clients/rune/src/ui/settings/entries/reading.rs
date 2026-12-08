//! What a screen reader is told without asking.
use super::{Category, Desk, Row, Spec, always, never};

pub(super) const READ_OUTPUT: Spec = Spec {
    category: Category::Notifications,
    title: "Read new output aloud",
    detail: |_| {
        "While VoiceOver or another screen reader is on, speak the lines the focused terminal \
         prints. Full-screen programs and what you type are never read."
    },
    aliases: "voiceover screen reader speech speak announce accessibility a11y output",
    shown: always,
    managed: never,
    row: Row::Switch {
        key: "set-read-output",
        on: Desk::read_output,
        press: Desk::toggle_read_output,
    },
};
