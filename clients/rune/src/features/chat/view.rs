//! The conversation, and the Chat / Terminal switch in the phone's top bar.

use phux_client_core::session::agent_transcript::{ToolStatus, TranscriptEntry};
use phux_design::State;
use phux_protocol::ids::ResourceId;
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use super::{Row, rows};
use crate::desk::Desk;
use crate::ui::tokens::{Paint, Tokens, Voice};
use crate::ui::{Button, PaneMode, Size, icons, pane_mode, pressable};

/// The two views of the shown agent, the current one selected.
pub(super) fn switch(desk: &Desk, id: &ResourceId, t: &Tokens) -> El {
    let on = desk.features.chat.on.contains(id);
    let (key, label, help) = if on {
        ("chat-show-terminal", "Terminal", "Show the live terminal")
    } else {
        (
            "chat-show-chat",
            "Chat",
            "Read this agent as a conversation",
        )
    };
    let id = id.clone();
    let action = pressable(key, t)
        .focusable(true)
        .label(label)
        .help(help)
        .on_press(move |d: &mut Desk| d.features.chat.toggle(&id));
    pane_mode(on, PaneMode::Chat, desk, false, action, "-chat", t)
}

/// The transcript, newest at the bottom, and a way to reply under it.
pub(super) fn conversation(
    desk: &Desk,
    id: &ResourceId,
    entries: &[TranscriptEntry],
    t: &Tokens,
) -> El {
    let s = &t.space;
    let open = &desk.features.chat.open;
    let reply = (desk.composer_owner().is_some() && desk.active_composer().is_none()).then(|| {
        Button::new("chat-reply", "Reply", ButtonVariant::Outline, Size::LARGE)
            .icon(&icons::PENCIL)
            .capsule()
            .build(t)
            .on_press(Desk::toggle_composer)
    });
    col()
        .key(format!("chat-{id}"))
        .role("log")
        .label("Conversation")
        .w_full()
        .h_full()
        .min_h(0.0)
        .scroll(rune::ScrollSpec { stick_bottom: true })
        .px(s.s3)
        .py(s.s3)
        .gap(s.s3)
        .children(rows(entries).into_iter().map(|row| match row {
            Row::User(words) => user(words, t),
            Row::Assistant(words) => said(words, t.roles.text.text.paint(), t),
            Row::Notice(words) => said(words, t.roles.text.dim.paint(), t),
            Row::Worked(steps) => {
                let shown = open.contains(&steps[0].id);
                worked(&steps, shown, t)
            }
        }))
        .children(reply.map(|button| row().w_full().justify_end().child(button)))
}

/// The person's prompt, on the trailing side.
fn user(words: &str, t: &Tokens) -> El {
    let s = &t.space;
    let bubble = text(words.to_owned())
        .font(t.phone.body)
        .color(t.roles.text.text.paint())
        .wrap()
        .selectable(true)
        .min_w(0.0)
        .shrink()
        .px(s.s3)
        .py(s.s2)
        .radius(t.radius.lg)
        .continuous_corners()
        .fill(t.roles.layer.raised.paint());
    row().w_full().justify_end().pl(s.s8).child(bubble)
}

fn said(words: &str, ink: rune::Color, t: &Tokens) -> El {
    text(words.to_owned())
        .font(t.phone.body)
        .color(ink)
        .wrap()
        .selectable(true)
        .w_full()
        .min_w(0.0)
}

/// A run of tool calls as one row; a tap lists them.
fn worked(steps: &[&TranscriptEntry], shown: bool, t: &Tokens) -> El {
    let s = &t.space;
    let first = steps[0].id.clone();
    let count = match steps.len() {
        1 => "1 step".to_owned(),
        n => format!("{n} steps"),
    };
    let words = format!("Worked · {count}");
    let head = pressable(format!("chat-worked-{first}"), t)
        .focusable(true)
        .label(words.clone())
        .expanded(shown)
        .min_h(s.touch_min)
        .child(
            row()
                .gap(s.s1)
                .items_center()
                .child(crate::ui::rows::disclosure(!shown, t.icon.size.sm, t))
                .child(
                    text(words)
                        .font(t.phone.caption.medium())
                        .color(t.roles.text.dim.paint()),
                ),
        )
        .on_press(move |d: &mut Desk| d.features.chat.toggle_fold(&first));
    let lines = shown.then(|| {
        col()
            .w_full()
            .gap(s.s1)
            .pl(s.s5)
            .children(steps.iter().map(|entry| step(entry, t)))
    });
    col().w_full().child(head).children(lines)
}

fn step(entry: &TranscriptEntry, t: &Tokens) -> El {
    let (words, failed) = entry.tool.as_ref().map_or_else(
        || (entry.text.clone(), false),
        |tool| {
            let words = format!("{} {}", tool.name, tool.summary);
            (words.trim().to_owned(), tool.status == ToolStatus::Error)
        },
    );
    let ink = if failed {
        t.status.state(State::Failed).tone.ink
    } else {
        t.roles.text.dim.paint()
    };
    text(words)
        .font(t.ty.mono)
        .color(ink)
        .wrap_anywhere()
        .w_full()
        .min_w(0.0)
}
