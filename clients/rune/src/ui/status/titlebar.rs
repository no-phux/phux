//! The band over the terminal (kit `WindowTitlebar`) and what it says:
//! the session and terminal on screen, the tabs, the terminal's size while
//! it changes, and the toolbar that shows on hover.

use crate::ui::tokens::Voice;
use crate::ui::tokens::layout::TITLEBAR;
use phux_config_core::rune::{TabBar, TitleBar};
use rune::{ChromeInsets, Color, Edge, El, Transition, el, row, text};
use rune_kit::WindowTitlebar;

use super::{Desk, Paint, Shortcut, Tokens, icons, tabs, tip};
use crate::ui::controls::terminal_icon_press;
use crate::ui::{PAD, motion, stage_gutters};

/// `e`, out of the accessibility tree when it says nothing: a reader
/// would stop on an empty label.
fn spoken_if_any(e: El, words: &str) -> El {
    if words.is_empty() { e.a11y_hidden() } else { e }
}

/// What is on screen, unless tabs say that already: the session on screen
/// and its pane's title. Both read the shown pane, so they change together,
/// in the frame its grid lands. A new session's caption replaces the old
/// in that frame, as its grid does ([`super::super::panes`]'s stage).
/// Within a session only the title moves: another pane's takes turns with
/// the last in place (the old fades out where it stood as the new fades
/// in), while a pane retitling itself is new text in place, as a window's
/// title is. Programs retitle many times a second (an agent's spinner, a
/// progress count), and a fade on each would keep the band drawing.
fn place(desk: &Desk, t: &Tokens) -> El {
    let session = desk.selected_session_name().unwrap_or_default();
    // The terminal's title grows from nothing into what is left, so a narrow
    // window cuts it before it cuts the session's name.
    // With no terminal on screen the window title is the app's own name.
    let title = (desk.shown_place())
        .map(|(label, _)| label)
        .filter(|label| *label != session && !label.is_empty());
    let pane = desk.shown_resource().map(ToString::to_string);
    let terminal = title.map(|title| {
        el().key("titlebar-title")
            .w(0.0)
            .grow(1.0)
            .min_w(0.0)
            .child(motion::turn(
                text(title)
                    .key(format!("title-{}", pane.unwrap_or_default()))
                    .font(t.ty.caption)
                    .color(t.roles.text.dim.paint())
                    .truncate(),
                t,
            ))
    });
    let pair = row()
        .w_full()
        .min_w(0.0)
        .gap(t.space.icon_gap)
        .items_center()
        .child(spoken_if_any(
            text(session.clone())
                .font(t.ty.label.medium())
                .color(t.roles.text.text.paint())
                .truncate(),
            &session,
        ))
        .children(terminal);
    motion::turns(
        row()
            .key("titlebar-place")
            .min_w(0.0)
            .shrink()
            .grow(TITLEBAR.place_share)
            .items_center()
            .child(swapped(desk, &session, pair)),
    )
}

/// The caption in a box of its session's own, which no transition carries
/// into the next session's: the two swap in one frame, the frame the new
/// session's grid lands.
fn swapped(desk: &Desk, session: &str, caption: El) -> El {
    let caption = row()
        .key(format!("session-{session}"))
        .w_full()
        .min_w(0.0)
        .items_center()
        .transition(Transition::none())
        .child(caption);
    if desk.stage_session().is_some_and(|(_, landing)| landing) {
        caption.instant_entrances()
    } else {
        caption
    }
}

/// At high zoom the strip gets the full width below the window controls.
fn stacked_tabs(desk: &Desk) -> bool {
    desk.compact_toolbar() && desk.tab_bar() == TabBar::Top && desk.has_tab_strip()
}

fn band_height(desk: &Desk, t: &Tokens, chrome: ChromeInsets) -> f32 {
    let height = t.space.titlebar_h.max(chrome.height);
    if stacked_tabs(desk) {
        height + t.space.titlebar_h
    } else {
        height
    }
}

/// With "Show toolbar on hover", the top edge reveals the toolbar over
/// the panes. It changes no terminal bounds.
pub(crate) fn hover_toolbar(desk: &Desk, p: &Tokens, chrome: ChromeInsets) -> Option<El> {
    let t = p;
    let shown = desk.pointer.toolbar || (desk.sidebar_narrow() && desk.sidebar_shown());
    (desk.title_bar() == TitleBar::Hover).then(|| {
        // The strip is where the pointer reveals the band: it takes the
        // band's height at once, and the band drops into it from the top
        // edge, fading up, and goes back up the same way.
        motion::steps(
            el().key("toolbar-reveal")
                .absolute(0.0, 0.0)
                .w_full()
                .h(if shown {
                    band_height(desk, t, chrome)
                } else {
                    t.space.icon_gap
                }),
        )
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
    let drag_strip = |height| {
        let strip = el().key("window-drag").w_full().h(height).window_drag();
        folder_drop(strip, desk, p)
    };
    match desk.title_bar() {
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
    let here =
        desk.tab_bar() == at && (at == TabBar::Bottom || desk.title_bar() == TitleBar::Hidden);
    if !here {
        return None;
    }
    let strip = tabs::strip(desk, p);
    let [left, right] = stage_gutters(desk, &p.space);
    let key = if at == TabBar::Bottom {
        "tab-bar-bottom"
    } else {
        "tab-bar-top"
    };
    Some(
        folder_drop(row().key(key), desk, p)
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

/// A folder dropped on `e`, where the tabs are or would be, opens a new
/// tab at it. The title bar's lane, the strip that stands for a hidden
/// title bar and the tab row are there with one tab as well as many; the
/// strip arrives with a second tab, or the first with the sidebar folded.
fn folder_drop(e: El, desk: &Desk, t: &Tokens) -> El {
    crate::features::tab_strip_drop(e.radius(t.radius.xs), desk, t)
}

fn caption_leading(desk: &Desk, lights: f32) -> f32 {
    // Only a docked sidebar owns the space under the traffic lights.
    if desk.sidebar_docked() { 0.0 } else { lights }
}

fn tab_lane(desk: &Desk, t: &Tokens) -> El {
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
    let lane_gap = t.space.icon_gap;
    let caption_add = desk.tabs_folded()
        && !desk.has_tab_strip()
        && desk.connection.client.is_some()
        && desk.can_create();
    folder_drop(row().key("titlebar-lane"), desk, t)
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
                .then(|| tabs::strip(desk, t))
                .flatten()
                .or_else(|| Some(place(desk, t))),
        )
        // Until the arrangement arrives the caption names the terminal.
        // Keep the same new-tab action without inventing a tab identity.
        .children(caption_add.then(|| tabs::new_tab_button(desk, t)))
        .child(
            row()
                .grow(1.0)
                .min_w(0.0)
                .justify_end()
                .items_center()
                .children(link),
        )
}

/// The draggable band stays clear of the platform's window controls.
fn band(desk: &Desk, p: &Tokens, mut chrome: ChromeInsets, fill: Color) -> El {
    let t = p;
    let s = &t.space;
    // Only while a resize is fresh; at rest the bar says nothing about it.
    // The words keep their room, so tabs never shift as they fade.
    let geometry = desk
        .last_size()
        .map_or_default(|(cols, rows)| format!("{cols}×{rows}"));
    let sizing = desk.size_glance().is_some();
    let sidebar = terminal_icon_press(
        &icons::SIDEBAR,
        "Sidebar",
        "sidebar-toggle",
        t,
        Desk::toggle_sidebar,
    )
    .expanded(desk.sidebar_shown())
    // A Mac reader hears no expanded state on a button: it says a
    // toggle's on or off.
    .checked(desk.sidebar_shown());
    let settings = terminal_icon_press(
        &icons::SETTINGS,
        "Settings",
        "settings-button",
        t,
        Desk::toggle_settings,
    );
    let [left, right] = stage_gutters(desk, s);
    chrome.leading = caption_leading(desk, chrome.leading);
    chrome.height = s.titlebar_h.max(chrome.height);
    let stacked = stacked_tabs(desk);
    let head = crate::ui::sidebar::folded_head(desk, t);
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
        .tabs(if stacked {
            el().grow(1.0)
        } else {
            tab_lane(desk, t)
        });
    for item in head.into_iter().flatten() {
        bar = bar.trailing(item);
    }
    for item in crate::features::titlebar(desk, p) {
        bar = bar.trailing(item);
    }
    if let Some(pill) = super::super::updates::pill(desk, p) {
        bar = bar.trailing(pill);
    }
    if !desk.compact_toolbar() {
        bar = bar.trailing(
            text(geometry)
                .font(t.ty.readout)
                .color(t.roles.text.dim.paint())
                .opacity(if sizing { 1.0 } else { 0.0 })
                .a11y_hidden(),
        );
    }
    let toolbar = bar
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
        .label("Toolbar");
    if !stacked {
        return toolbar;
    }
    rune::col().w_full().child(toolbar).child(
        row()
            .w_full()
            .h(s.titlebar_h)
            .fill(fill)
            .px(s.s2)
            .items_center()
            .child(tab_lane(desk, t)),
    )
}
