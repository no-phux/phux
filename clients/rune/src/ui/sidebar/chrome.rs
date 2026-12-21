//! Search, inbox and creation controls around the session navigator.

use phux_design::Tone;
use rune::{Color, El, Icon, el, row, text};
use rune_kit::{Button, ButtonVariant, IconButton, IconButtonVariant};

use super::super::tokens::Voice;
use super::super::{Paint, Tokens, icons, pressable, tip};
use crate::desk::Desk;
use crate::keys::Shortcut;

/// A hairline in flow on the footer's content inset, clear of the hit areas.
pub(super) fn rule(t: &Tokens) -> El {
    let s = &t.space;
    rune::rule(s.hairline / 2.0, t.roles.border.muted.paint())
        .key("sidebar-footer-rule")
        .w_full()
        .inert()
        .a11y_hidden()
}

/// A quiet navigation control on the footer's height and radius, with a
/// pointer wash and a group so its mark and words can brighten on hover.
fn nav_button(key: &'static str, t: &Tokens, compact: bool) -> El {
    let s = &t.space;
    pressable(key, t)
        .role("button")
        .focusable(true)
        .min_w(s.pointer_min)
        .min_h(if compact { s.pointer_min } else { s.row_h })
        .radius(t.radius.sm)
        .px(s.s2)
        .gap(s.s1)
        .items_center()
        .hover_group()
}

fn nav_mark(glyph: &'static Icon, t: &Tokens) -> El {
    rune::icon(glyph, t.icon.size.sm)
        .color(t.roles.text.dim.paint())
        .group_color(t.roles.text.text.paint())
        .a11y_hidden()
}

/// How much of its name the session switcher can show before it would
/// squeeze the view picker: the full command, the short verb, or icon alone.
fn switch_label(desk: &Desk, t: &Tokens, view: &str) -> &'static str {
    let s = &t.space;
    let content = (desk.sidebar_width() - 2.0 * s.s2).max(0.0);
    let glyph = t.icon.size.sm;
    let switch_chrome = 2.0 * s.s2 + glyph + s.s1;
    let title = rune::text::measure(view, &[], t.ty.label.semibold(), None).0;
    let view_least = 2.0 * s.s2 + s.s1 + glyph + title.min(s.s12);
    let room = content - s.s1 - view_least;
    let fits = |words: &str| {
        rune::text::measure(words, &[], t.ty.caption.medium(), None).0 + switch_chrome + s.s1
            <= room
    };
    if fits("Switch Session") {
        "Switch Session"
    } else if fits("Switch") {
        "Switch"
    } else {
        ""
    }
}

/// Keep navigation outside the tree's focus-follows group. The view title
/// gives way first, leaving the switcher and the picker mark in reach.
pub(super) fn navigation(desk: &Desk, t: &Tokens) -> El {
    let s = &t.space;
    let compact = desk.sidebar_compact();
    let title = desk.views.title();
    let view = nav_button("sidebar-view", t, compact)
        .w(0.0)
        .grow(1.0)
        .border(s.hairline, Color::TRANSPARENT)
        .hover_border(t.roles.border.muted.paint())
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
        .child(nav_mark(&icons::CHEVRON_UP_DOWN, t));
    let switch = nav_button("sidebar-switch-session", t, compact)
        .fill(t.roles.layer.raised.paint())
        .border(s.hairline, t.roles.border.muted.paint())
        .hover_border(t.roles.border.control.paint())
        .press_border(t.roles.border.control.paint())
        .label("Switch Session")
        .on_press(|d: &mut Desk, tx: &mut rune::Tx| d.shortcut(Shortcut::SwitchSession, tx))
        .child(nav_mark(&icons::SESSIONS, t));
    let label = switch_label(desk, t, title);
    let switch = if label.is_empty() {
        switch
    } else {
        switch.child(
            text(label)
                .key("sidebar-switch-label")
                .font(t.ty.caption.medium())
                .color(t.roles.text.dim.paint())
                .group_color(t.roles.text.text.paint())
                .a11y_hidden(),
        )
    };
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
    let Some(agent) = agent else {
        let pane = foot(
            desk,
            "Pane",
            "new-terminal",
            Shortcut::NewTerminal,
            t,
            Desk::new_terminal,
        );
        return pair(desk, t, "Pane", "Session", pane, session);
    };
    let button = plus(agent.title, agent.key, agent.enabled, agent.start, t).label(agent.label);
    pair(desk, t, "Session", agent.title, session, button)
}

/// Side by side when both labels and their kit push-button chrome fit, else
/// stacked so neither is squeezed at a narrow rail.
fn pair(desk: &Desk, t: &Tokens, first: &str, second: &str, a: El, b: El) -> El {
    let s = &t.space;
    let content = (desk.sidebar_width() - 2.0 * s.s2).max(0.0);
    let font = t.ty.body.medium();
    let words = |label: &str| rune::text::measure(label, &[], font, None).0;
    // The kit regular push button: s3 padding each side, an s4 glyph and icon_gap.
    let chrome = 2.0 * s.s3 + s.s4 + s.icon_gap;
    let needed = 2.0 * chrome + words(first) + words(second) + 2.0 * s.s1;
    let pair = if content >= needed {
        rune::row()
    } else {
        rune::col()
    };
    pair.w_full()
        .role("group")
        .label("Create")
        .gap(s.s1)
        .child(a)
        .child(b)
}

/// New pane, in the creation buttons' outlined style so it reads apart
/// from the quiet navigation utilities beside it.
pub(super) fn add_pane(desk: &Desk, t: &Tokens) -> El {
    let button = IconButton::new(&icons::PLUS)
        .variant(IconButtonVariant::Outline)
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
    let host = super::super::machines::switch_at("titlebar-machine-switch", desk, t).shrink();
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
