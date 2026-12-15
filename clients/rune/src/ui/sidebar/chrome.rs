//! Search, inbox and creation controls around the session navigator.

use phux_design::Tone;
use rune::{El, Icon, el};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant};

use super::super::{Paint, Tokens, icons, tip};
use crate::desk::Desk;
use crate::keys::Shortcut;

/// A divider in the existing section padding, outside the hit areas.
pub(super) fn rule(t: &Tokens) -> El {
    let s = &t.space;
    rune::rule(s.hairline / 2.0, t.roles.border.muted.paint())
        .pin(Some(s.s3), Some(0.0), Some(s.s3), None)
        .inert()
        .a11y_hidden()
}

pub(super) fn creation(desk: &Desk, t: &Tokens, agent: Option<crate::features::Starter>) -> El {
    let session = foot(
        desk,
        "Session",
        "new-session",
        Shortcut::NewSession,
        t,
        Desk::new_session,
    );
    let pair = if desk.sidebar_width() < super::super::tokens::layout::SIDEBAR_SET.0 + t.space.s12 {
        rune::col()
    } else {
        rune::row()
    };
    let pair = pair.w_full().gap(t.space.s1);
    let Some(agent) = agent else {
        return pair
            .child(foot(
                desk,
                "Pane",
                "new-terminal",
                Shortcut::NewTerminal,
                t,
                Desk::new_terminal,
            ))
            .child(session);
    };
    let button = plus(agent.title, agent.key, agent.enabled, agent.start, t).label(agent.label);
    pair.child(session).child(button)
}

pub(super) fn add_pane(desk: &Desk, t: &Tokens) -> El {
    let button = IconButton::new(&icons::PLUS)
        .variant(IconButtonVariant::GhostMuted)
        .label("New Pane")
        .disabled(!desk.can_create())
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| {
            d.new_terminal();
            super::return_from_sidebar(d, tx);
        })
        .build(&t.kit)
        .key("new-terminal");
    tip(
        &desk.features.keys,
        button,
        "New Pane",
        Shortcut::NewTerminal,
    )
}

fn action(
    glyph: &'static Icon,
    label: &'static str,
    key: &'static str,
    t: &Tokens,
    press: impl Fn(&mut Desk) + 'static,
) -> El {
    IconButton::new(glyph)
        .variant(IconButtonVariant::GhostMuted)
        .label(label)
        .on_press(press)
        .build(&t.kit)
        .key(key)
        .radius(t.radius.sm)
}

/// The way to the palette: an icon beside the inbox, its chord waiting in
/// the tooltip, so the list starts right under the window's top edge. It
/// says the command's own name, as the palette and the menu bar do.
pub(super) fn search(desk: &Desk, t: &Tokens) -> El {
    let words = crate::keys::command(Shortcut::Palette).map_or_default(crate::keys::Command::label);
    let button = action(
        &icons::SEARCH,
        "Command palette",
        "sidebar-search",
        t,
        Desk::toggle_palette,
    )
    .label(words.clone());
    tip(&desk.features.keys, button, words, Shortcut::Palette)
}

/// Shown only while the server keeps the machine awake, saying why; a
/// click opens the palette on the keep-awake modes.
pub(super) fn awake_button(desk: &Desk, t: &Tokens) -> Option<El> {
    let awake = desk
        .connection
        .keep_awake
        .as_ref()
        .filter(|a| a.holding())?;
    let words = awake.words();
    let button = action(
        &icons::AWAKE,
        "Keep awake",
        "keep-awake",
        t,
        |d: &mut Desk| {
            d.toggle_palette();
            d.palette_query.replace_text("Keep awake");
        },
    );
    Some(button.label(words.clone()).help(words))
}

/// The way into the inbox, with a dot in the needs-you tone when work
/// waits; its tooltip carries the count and the chord.
pub(super) fn inbox_button(desk: &Desk, waiting: usize, t: &Tokens) -> El {
    let needs = t.status.tone(Tone::NeedsYou);
    let words = phux_design::plural("count.needs_you", u64::try_from(waiting).unwrap_or(0))
        .unwrap_or_else(|| waiting.to_string());
    let button = action(
        &icons::INBOX,
        "Inbox",
        "inbox-button",
        t,
        Desk::toggle_inbox,
    )
    .label(format!("Inbox, {waiting} waiting"));
    let words = format!("Inbox, {words}");
    tip(&desk.features.keys, button, words, Shortcut::Inbox).children((waiting > 0).then(|| {
        let size = super::super::state_marks::dot_size(t);
        el().pin(None, Some(t.space.s1), Some(t.space.s1), None)
            .size(size, size)
            .radius(t.radius.full)
            .fill(needs.ink)
            .inert()
            .a11y_hidden()
    }))
}

/// Stable-width creation controls (kit ghost buttons); keyboard hints wait
/// in the tooltip instead of moving labels. A click hands the keyboard back
/// to the terminal, or the next Space would create another.
fn foot(
    desk: &Desk,
    label: &'static str,
    key: &'static str,
    action: Shortcut,
    t: &Tokens,
    press: fn(&mut Desk),
) -> El {
    // Nothing can be made until the link is up: dimmed, saying why.
    let up = desk.can_create();
    let title = if action == Shortcut::NewSession {
        "Terminal"
    } else {
        label
    };
    let button = plus(title, key, up, press, t).label(format!("New {label}"));
    if !up {
        return button.help("Connecting…");
    }
    tip(&desk.features.keys, button, format!("New {label}"), action)
}

fn plus(title: &'static str, key: &'static str, up: bool, press: fn(&mut Desk), t: &Tokens) -> El {
    Button::new(title)
        .variant(ButtonVariant::GhostMuted)
        .icon(&icons::PLUS)
        .disabled(!up)
        .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
            press(d);
            super::return_from_sidebar(d, tx);
        })
        .build(&t.kit)
        .key(key)
        .radius(t.radius.sm)
        .grow(1.0)
        .min_w(0.0)
        .disabled(!up)
        .focusable(up)
}
