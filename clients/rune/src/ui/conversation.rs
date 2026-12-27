//! The conversation, and the Chat / Terminal switch in the phone's top bar.

use phux_client_core::session::agent_transcript::{ToolStatus, TranscriptEntry};
use phux_design::State;
use rune::{El, col, row, text};
use rune_kit::ButtonVariant;

use super::tokens::{Paint, Tokens, Voice};
use super::{Button, PaneMode, Size, icons, pane_mode, pressable};
use crate::conversation::{Row, rows};
use crate::desk::Desk;

/// The two views of the shown agent, the current one selected.
pub(crate) fn switch(
    desk: &Desk,
    on: bool,
    toggle: impl Fn(&mut Desk) + 'static,
    t: &Tokens,
) -> El {
    let (key, label, help) = if on {
        ("chat-show-terminal", "Terminal", "Show the live screen")
    } else {
        (
            "chat-show-chat",
            "Chat",
            "Read this agent as a conversation",
        )
    };
    let action = pressable(key, t)
        .focusable(true)
        .label(label)
        .help(help)
        .on_press(toggle);
    pane_mode(on, PaneMode::Chat, desk, false, action, "-chat", t)
}

/// The transcript, newest at the bottom, and a way to reply under it.
pub(crate) fn log(desk: &Desk, key: &str, entries: &[TranscriptEntry], t: &Tokens) -> El {
    let s = &t.space;
    let is_open = |first: &str| {
        let phone = desk.phone.as_ref();
        phone.is_some_and(|phone| phone.steps_shown.contains(first))
    };
    let reply = (desk.composer_owner().is_some() && desk.active_composer().is_none()).then(|| {
        Button::new("chat-reply", "Reply", ButtonVariant::Outline, Size::LARGE)
            .icon(&icons::PENCIL)
            .capsule()
            .build(t)
            .on_press(Desk::toggle_composer)
    });
    col()
        .key(key.to_owned())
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
                let shown = is_open(&steps[0].id);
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
                .child(super::rows::disclosure(!shown, t.icon.size.sm, t))
                .child(
                    text(words)
                        .font(t.phone.caption.medium())
                        .color(t.roles.text.dim.paint()),
                ),
        )
        .on_press(move |d: &mut Desk| toggle_steps(d, &first));
    let lines = shown.then(|| {
        col()
            .w_full()
            .gap(s.s1)
            .pl(s.s5)
            .children(steps.iter().map(|entry| step(entry, t)))
    });
    col().w_full().child(head).children(lines)
}

/// Open the run of tool calls that starts with `first`, or fold it again.
fn toggle_steps(desk: &mut Desk, first: &str) {
    let Some(phone) = desk.phone.as_mut() else {
        return;
    };
    if !phone.steps_shown.remove(first) {
        phone.steps_shown.insert(first.to_owned());
    }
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
