//! Search, inbox and creation controls around the session navigator.

use phux_design::Tone;
use rune::{El, Icon, el, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant};

use super::super::tokens::Voice;
use super::super::{Paint, Tokens, icons, pressable, tip};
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

/// Keep navigation outside the tree's focus-follows group. The view title
/// gives way first, leaving the switcher and the picker mark in reach.
pub(super) fn navigation(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let title = desk.views.title();
    let button = |key: &'static str| {
        pressable(key, t)
            .role("button")
            .focusable(true)
            .min_w(s.pointer_min)
            .min_h(if desk.sidebar_compact() {
                s.pointer_min
            } else {
                s.row_h
            })
            .radius(t.radius.sm)
            .px(s.s2)
            .gap(s.s1)
            .items_center()
    };
    let mark = |glyph: &'static Icon| {
        rune::icon(glyph, t.icon.size.sm)
            .color(t.roles.text.dim.paint())
            .a11y_hidden()
    };
    let view = button("sidebar-view")
        .w(0.0)
        .grow(1.0)
        .label(format!("Sidebar view: {title}"))
        .help(format!("Choose sidebar view · {title}"))
        .on_press(Desk::choose_sidebar_view)
        .child(
            text(title.to_owned())
                .font(t.ty.label.semibold())
                .color(t.roles.text.text.paint())
                .min_w(0.0)
                .shrink()
                .truncate()
                .a11y_hidden(),
        )
        .child(mark(&icons::CHEVRON_UP_DOWN));
    let switch = button("sidebar-switch-session")
        .label("Switch Session")
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.shortcut(Shortcut::SwitchSession, tx))
        .child(mark(&icons::SESSIONS))
        .child(
            text("Switch")
                .font(t.ty.caption.medium())
                .color(t.roles.text.dim.paint())
                .a11y_hidden(),
        );
    row()
        .role("group")
        .label("Sidebar navigation")
        .w_full()
        .gap(s.s1)
        .child(view)
        .child(tip(
            &desk.features.keys,
            switch,
            "Switch Session",
            Shortcut::SwitchSession,
        ))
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
    search_at("sidebar-search", desk, t)
}

fn search_at(key: &'static str, desk: &Desk, t: &Tokens) -> El {
    let words = crate::keys::command(Shortcut::Palette).map_or_default(crate::keys::Command::label);
    let button = action(
        &icons::SEARCH,
        "Command palette",
        key,
        t,
        Desk::toggle_palette,
    )
    .label(words.clone());
    tip(&desk.features.keys, button, words, Shortcut::Palette)
}

/// Shown only while the server keeps the machine awake, saying why; a
/// click opens the palette on the keep-awake modes.
pub(super) fn awake_button(desk: &Desk, t: &Tokens) -> Option<El> {
    awake_at("keep-awake", desk, t)
}

fn awake_at(key: &'static str, desk: &Desk, t: &Tokens) -> Option<El> {
    let awake = desk
        .connection
        .keep_awake
        .as_ref()
        .filter(|a| a.holding())?;
    let words = awake.words();
    let button = action(&icons::AWAKE, "Keep awake", key, t, |d: &mut Desk| {
        d.toggle_palette();
        d.palette_query.replace_text("Keep awake");
    });
    Some(button.label(words.clone()).help(words))
}

/// The way into the inbox, with a dot in the needs-you tone when work
/// waits; its tooltip carries the count and the chord.
pub(super) fn inbox_button(desk: &Desk, waiting: usize, t: &Tokens) -> El {
    inbox_at("inbox-button", desk, waiting, t)
}

fn inbox_at(key: &'static str, desk: &Desk, waiting: usize, t: &Tokens) -> El {
    let needs = t.status.tone(Tone::NeedsYou);
    let words = phux_design::plural("count.needs_you", u64::try_from(waiting).unwrap_or(0))
        .unwrap_or_else(|| waiting.to_string());
    let button = action(&icons::INBOX, "Inbox", key, t, Desk::toggle_inbox)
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

/// Stable-width creation controls; keyboard hints wait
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
    let button = plus(label, key, up, press, t).label(format!("New {label}"));
    if !up {
        return button.help("Connecting…");
    }
    tip(&desk.features.keys, button, format!("New {label}"), action)
}

fn plus(title: &'static str, key: &'static str, up: bool, press: fn(&mut Desk), t: &Tokens) -> El {
    Button::new(title)
        .variant(ButtonVariant::Outline)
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

/// The sidebar head's host, palette, keep-awake and inbox, for the title
/// bar while the sidebar is folded away: folding moves the tabs to the top
/// and should lose nothing else. `None` while the sidebar shows them itself.
pub(in crate::ui) fn folded_head(desk: &Desk, t: &Tokens) -> Option<Vec<El>> {
    if !desk.tabs_folded() || desk.sidebar_shown() || desk.compact_toolbar() {
        return None;
    }
    let mut counts = super::super::state_marks::Counts::default();
    if let Some(topology) = desk.connection.topology.as_ref() {
        for pane in &topology.panes {
            counts.add(desk.activities.mark(&pane.terminal_id));
        }
    }
    let waiting = desk.inbox.approvals.len() + counts.waiting();
    let host = super::super::machines::switch_at("titlebar-machine-switch", desk, t)
        .shrink()
        .max_w(t.space.s8 * 5.0);
    let tools = [host, search_at("titlebar-search", desk, t)]
        .into_iter()
        .chain(awake_at("titlebar-keep-awake", desk, t))
        .chain(std::iter::once(inbox_at(
            "titlebar-inbox",
            desk,
            waiting,
            t,
        )))
        .collect();
    Some(tools)
}
