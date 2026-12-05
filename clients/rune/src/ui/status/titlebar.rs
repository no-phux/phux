//! The band over the terminal (kit `WindowTitlebar`) and what it says:
//! the session and terminal on screen, the tabs, the link's trouble, the
//! terminal's size while it changes, and the toolbar that shows on hover.

use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::TITLEBAR;
use phux_client_runtime::control::Status;
use phux_config_core::rune::{TabBar, TitleBar};
use phux_design::State;
use rune::{ChromeInsets, Color, Edge, El, el, row, text};
use rune_kit::WindowTitlebar;

use super::{Desk, Paint, Shortcut, Tokens, badge, icons, tabs, tip};
use crate::ui::controls::terminal_icon_press;
use crate::ui::{PAD, motion, stage_gutters};

/// How the link is, when it isn't simply up: a healthy window says nothing.
/// Each state is the status ladder's mark, a sentence-case word and the
/// state's tone together (docs/design-language.md): on the way up is the
/// working tone's `Connecting…`, gone is the failed tone's `Lost`.
fn link_trouble(desk: &Desk, t: &Tokens) -> Option<El> {
    match desk.connection.status {
        _ if desk.connection.client.is_none() && desk.link_word() != "connecting" => Some(lost(t)),
        Status::Attached => None,
        // Negotiated is a step on the way up, not a state to read.
        Status::Idle | Status::Connecting | Status::Negotiated => Some(link_status(
            t,
            "link-connecting",
            State::Working,
            "Connecting…",
        )),
        Status::Closed | Status::Failed => Some(lost(t)),
    }
}

fn lost(t: &Tokens) -> El {
    let word = sentence(State::Lost.word().unwrap_or("lost"));
    link_status(t, "link-lost", State::Lost, &word)
}

/// `word` with its first letter capital, as a status reads alone.
fn sentence(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The link's state in the title bar: `state`'s mark and `word` in its
/// tone, spoken once as the word.
fn link_status(t: &Tokens, key: &'static str, state: State, word: &str) -> El {
    let tone = t.status.state(state).tone.ink;
    row()
        .key(key)
        .gap(t.space.s1)
        .items_center()
        .label(word.to_owned())
        .child(badge::mark(t, state, t.icon.size.xs).a11y_hidden())
        .child(
            text(word.to_owned())
                .font(t.ty.caption.medium())
                .color(tone)
                .a11y_hidden(),
        )
}

/// `e`, out of the accessibility tree when it says nothing: a reader
/// would stop on an empty label.
fn spoken_if_any(e: El, words: &str) -> El {
    if words.is_empty() { e.a11y_hidden() } else { e }
}

/// What is on screen, unless tabs say that already.
fn place(desk: &Desk, t: &Tokens) -> El {
    let session = desk.selected_session_name().unwrap_or_default();
    let title = desk.window_title().to_owned();
    // The window title ends in its session; here that sits in front.
    let title = title
        .strip_suffix(&format!(" — {session}"))
        .map_or_else(|| title.clone(), str::to_owned);
    // The terminal's title grows from nothing into what is left, so a narrow
    // window cuts it before it cuts the session's name.
    // With no terminal on screen the window title is the app's own name.
    let terminal =
        (desk.connection.shown.is_some() && title != session && !title.is_empty()).then(|| {
            el().w(0.0).grow(1.0).min_w(0.0).child(
                text(title)
                    .font(t.ty.caption)
                    .color(t.roles.text.dim.paint())
                    .truncate(),
            )
        });
    row()
        .gap(t.space.icon_gap)
        .min_w(0.0)
        .shrink()
        .grow(TITLEBAR.place_share)
        .items_center()
        .child(spoken_if_any(
            text(session.clone())
                .font(t.ty.label.medium())
                .color(t.roles.text.text.paint())
                .truncate(),
            &session,
        ))
        .children(terminal)
}

/// With "Show toolbar on hover", the top edge reveals the toolbar over
/// the panes. It changes no terminal bounds.
pub(crate) fn hover_toolbar(desk: &Desk, p: &Tokens, chrome: ChromeInsets) -> Option<El> {
    let t = p;
    let shown = desk.pointer.toolbar || (desk.sidebar_narrow() && desk.sidebar_shown());
    (desk.settings.title_bar == TitleBar::Hover).then(|| {
        // The strip is where the pointer reveals the band: it takes the
        // band's height at once, and the band drops into it from the top
        // edge, fading up, and goes back up the same way.
        el().key("toolbar-reveal")
            .absolute(0.0, 0.0)
            .w_full()
            .h(if shown {
                t.space.titlebar_h.max(chrome.height)
            } else {
                t.space.icon_gap
            })
            .frame_motion(rune::Anim::INSTANT)
            .on_hover_change(|d: &mut Desk, over, _| d.pointer.toolbar = over)
            .children(shown.then(|| {
                el().key("toolbar-band")
                    .w_full()
                    .transition(crate::ui::motion::slide_fade(Edge::Top, t.motion.pop, t))
                    .child(band(
                        desk,
                        p,
                        chrome,
                        if desk.flush() {
                            t.roles.layer.ground.paint()
                        } else {
                            t.roles.layer.sidebar.paint()
                        },
                    ))
            }))
    })
}

/// What sits where the title bar would: the band itself, or with
/// `title-bar = "hidden"` the tabs as a row of their own (`tab-bar = "top"`)
/// or a thin strip, either of which still moves the window.
pub(crate) fn top(desk: &Desk, p: &Tokens, chrome: ChromeInsets) -> Option<El> {
    let drag_strip = |height| el().key("window-drag").w_full().h(height).window_drag();
    match desk.settings.title_bar {
        TitleBar::Shown => Some(band(desk, p, chrome, Color::TRANSPARENT)),
        TitleBar::Hover => (chrome.height > 0.0).then(|| drag_strip(chrome.height)),
        TitleBar::Hidden => {
            let [left, right] = stage_gutters(desk, &p.space);
            let leading = caption_leading(desk, chrome.leading);
            // One tab leaves the thin strip; a second opens it to the tabs.
            let heights = [
                p.space.s2.max(chrome.height),
                p.space.titlebar_h.max(chrome.height),
            ];
            let tabs = tab_row(desk, p, TabBar::Top, heights).map(|row| {
                row.pl((left + PAD).max(leading))
                    .pr((right + PAD).max(chrome.trailing))
                    .window_drag()
            });
            Some(tabs.unwrap_or_else(|| drag_strip(heights[0])))
        }
    }
}

/// The tabs on a row of their own at `at`: under the panes with
/// `tab-bar = "bottom"`, or along the top with the title bar hidden. The
/// row stays while a session has one tab, the first of `heights` tall,
/// and grows to the second on the drawer spring when the strip arrives,
/// the panes moving with it ([`Desk::tab_strip_moving`]); it closes the
/// same way.
pub(crate) fn tab_row(desk: &Desk, p: &Tokens, at: TabBar, heights: [f32; 2]) -> Option<El> {
    let here = desk.tab_bar() == at
        && (at == TabBar::Bottom || desk.settings.title_bar == TitleBar::Hidden);
    if !here {
        return None;
    }
    let strip = tabs::strip(desk, p);
    let [left, right] = stage_gutters(desk, &p.space);
    Some(
        row()
            .key(if at == TabBar::Bottom {
                "tab-bar-bottom"
            } else {
                "tab-bar-top"
            })
            .w_full()
            .h(heights[usize::from(strip.is_some())])
            .clip_rounded(0.0)
            .pl(left + PAD)
            .pr(right + PAD)
            .items_center()
            .children(strip.map(|strip| {
                row()
                    .grow(1.0)
                    .min_w(0.0)
                    .h_full()
                    .items_center()
                    .on_layout(|d: &mut Desk, rect| d.connection.tabs.room = rect[2])
                    .transition(motion::fade_on(p.motion.drawer, p))
                    .child(strip)
            })),
    )
}

fn caption_leading(desk: &Desk, lights: f32) -> f32 {
    // Only a docked sidebar owns the space under the traffic lights.
    if desk.sidebar_docked() { 0.0 } else { lights }
}

/// The draggable band stays clear of the platform's window controls.
fn band(desk: &Desk, p: &Tokens, mut chrome: ChromeInsets, fill: Color) -> El {
    let t = p;
    let s = &t.space;
    // Only while a resize is fresh; at rest the bar says nothing about it.
    // The words keep their room, so tabs never shift as they fade.
    let geometry = desk
        .last_size()
        .map(|(cols, rows)| format!("{cols}×{rows}"))
        .unwrap_or_default();
    let sizing = desk.size_glance().is_some();
    let sidebar = terminal_icon_press(
        &icons::SIDEBAR,
        "Sidebar",
        "sidebar-toggle",
        t,
        Desk::toggle_sidebar,
    )
    .expanded(desk.sidebar_shown());
    let settings = terminal_icon_press(
        &icons::SETTINGS,
        "Settings",
        "settings-button",
        t,
        Desk::toggle_settings,
    );
    // Where a ⌘-click goes, as a browser shows it: in the room the tabs
    // leave, so pointing at a link never squeezes them.
    let link = desk.pointer.hover.as_ref().map(|(_, link)| {
        text(link.url.clone())
            .font(t.ty.caption)
            .color(t.roles.accent.accent_text.paint())
            .truncate()
    });
    // Everything between the sidebar's button and the window's own words:
    // its width is the room the tabs are cut from.
    let lane_gap = s.icon_gap;
    let lane = row()
        .key("titlebar-lane")
        .grow(1.0)
        .min_w(0.0)
        .h_full()
        .gap(lane_gap)
        .items_center()
        .on_layout(move |d: &mut Desk, rect| {
            if d.tab_bar() == TabBar::Top {
                // The link preview occupies a sibling lane and its gap,
                // even when it has no text. Budget that gap before sizing tabs.
                d.connection.tabs.room = (rect[2] - lane_gap).max(0.0);
            }
        })
        .children(
            (desk.tab_bar() == TabBar::Top)
                .then(|| tabs::strip(desk, p))
                .flatten()
                .or_else(|| Some(place(desk, t))),
        )
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_end()
                .items_center()
                .children(link),
        );
    let [left, right] = stage_gutters(desk, s);
    chrome.leading = caption_leading(desk, chrome.leading);
    chrome.height = s.titlebar_h.max(chrome.height);
    let mut bar = WindowTitlebar::from_insets(chrome)
        .height(chrome.height)
        .leading_padding((left + PAD - chrome.leading).max(s.s2))
        .trailing_padding((right + PAD - chrome.trailing).max(s.s2))
        .gap(s.icon_gap)
        .fill(fill)
        .leading(tip(
            &desk.features.keys,
            sidebar,
            "Sidebar",
            Shortcut::ToggleSidebar,
        ))
        .tabs(lane);
    for item in crate::features::titlebar(desk, p) {
        bar = bar.trailing(item);
    }
    if let Some(trouble) = link_trouble(desk, t) {
        bar = bar.trailing(trouble);
    }
    if let Some(pill) = super::super::updates::pill(desk, p) {
        bar = bar.trailing(pill);
    }
    bar.trailing(
        text(geometry)
            .font(t.ty.readout)
            .color(t.roles.text.dim.paint())
            .opacity(if sizing { 1.0 } else { 0.0 })
            .a11y_hidden(),
    )
    .trailing(
        row()
            .gap(s.s0_5)
            .items_center()
            .child(super::super::news::bell(desk, p))
            .child(tip(
                &desk.features.keys,
                settings,
                "Settings",
                Shortcut::Settings,
            )),
    )
    .build(&t.kit)
}
