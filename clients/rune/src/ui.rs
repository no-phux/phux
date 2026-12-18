//! The window: a session sidebar, the terminal, and a status line.

use std::cell::RefCell;
#[cfg(test)]
use std::rc::Rc;

use rune::{Cx, El, col, el, row};

use crate::desk::Desk;
use crate::desk::surfaces::Surface;
use phux_config_core::rune::TabBar;
use phux_design::tokens::Space;

mod archived_relaunch;
mod badge;
mod chief;
mod controls;
pub(crate) use controls::{
    Button, CloseAt, Cover, Field, Level, Pressable, Rule, Sheet, Size, button, centred_line,
    close_button, empty_state, error_line, footer_hints, form_type, grown, heading, icon_press,
    keep_from_pane, keycap, keycaps, lifted, marked_state, pressable, row_action, tip,
    under_pointer, until_pointer,
};
pub(crate) mod delay;
mod documents;
pub(crate) mod element_keys;
#[allow(clippy::disallowed_methods)] // illustration art
mod galaxy;
pub(crate) mod icons;
mod inbox;
mod item;
mod machines;
pub(crate) mod motion;
mod news;
mod onboarding;
mod overlay;
pub(crate) use inbox::item_key as inbox_item_key;
pub(crate) use overlay::key_hint;
mod pair;
mod palette;
mod pane_marks;
mod panes;
mod phone;
pub(crate) use phone::edge_color as phone_edge_color;
pub(crate) use phone::navigation::native_menu as phone_menu;
pub(crate) use phone::page_tokens as phone_page_tokens;
mod playground;
mod popup;
pub(crate) mod questions;
pub(crate) mod rows;
pub(crate) use rows::{ListRow, Rhythm};
pub(crate) use settings::{run_setting, setting_aliases, setting_items};
mod settings;
mod sidebar;
pub(crate) use sidebar::focus_target as sidebar_focus_target;
pub(crate) use sidebar::{
    Drawn as SidebarDrawn, drawn as sidebar_drawn, session_fold as sidebar_session_fold,
};
// Plugin sections draw on the desktop only.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(crate) use sidebar::{Heading as SidebarHeading, return_from_sidebar};
mod spatial;
mod state_marks;
mod status;
mod tabs;
pub(crate) use tabs::tab_hits;
#[allow(clippy::disallowed_methods)] // illustration art
mod texture;
mod tile;
#[cfg(feature = "opencode-view")]
pub(crate) use tile::pane_mode;
#[allow(clippy::disallowed_methods)] // owner path: the tokens' own raw values
pub(crate) mod tokens;
mod updates;
mod which_key;

pub(crate) use tokens::{Paint, Tokens};

#[cfg(test)]
mod gallery_tests;
#[cfg(test)]
mod separator_tests;

/// The app chord's modifier as shown beside an action.
pub(crate) const MOD: &str = if cfg!(any(target_os = "macos", target_os = "ios")) {
    "⌘"
} else {
    "Ctrl+Shift+"
};
/// Space between a desktop terminal card's edge and its grid.
pub(crate) use tokens::TERMINAL_PAD as PAD;

/// A phone grid's inset from the screen's edges, in points: column 1 clears
/// the display's rounded corner.
pub(crate) const PHONE_PAD: f32 = phux_design::tokens::SPACE.s2;

/// The phone insets the grid a little inside the system safe area.
const fn terminal_padding(desk: &Desk) -> f32 {
    if desk.phone.is_some() { PHONE_PAD } else { PAD }
}

/// The desktop stage's side gutters. Chrome uses these same edges to line
/// up with the grid, one terminal inset further in.
fn stage_gutters(desk: &Desk, s: &Space) -> [f32; 2] {
    let right = if desk.flush() { 0.0 } else { s.card_gap };
    let left = if desk.sidebar_docked() { 0.0 } else { right };
    [left, right]
}

/// The tokens for a theme, or the system appearance with none, as a
/// window with no machine, glass or accessibility setting has them.
#[cfg(test)]
pub(crate) fn tokens_for(dark: bool, theme: Option<&crate::theme::Theme>) -> Rc<Tokens> {
    Tokens::resolve(&tokens::Inputs {
        theme: theme.copied(),
        ..tokens::Inputs::system(dark)
    })
}

thread_local! {
    /// Kit overlays (menus, selects, popovers, toast regions) a view built
    /// this run, mounted above the window by [`rune_kit::root`].
    static KIT_LAYER: RefCell<Vec<El>> = const { RefCell::new(Vec::new()) };
}

/// Mount `overlay` in the kit layer above the window. Call it
/// from a view that runs every frame, never from inside a `memo`, whose
/// closure does not run when its version holds.
pub(crate) fn kit_overlay(overlay: El) {
    KIT_LAYER.with_borrow_mut(|layer| layer.push(overlay));
}

/// The window and phone roots: phux's own surfaces in `base`, the kit's
/// overlays above them, the root carrying the kit's hover curves.
pub(crate) fn view(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    crate::perf::launch::mark(crate::perf::launch::Mark::ChromeFrame);
    KIT_LAYER.with_borrow_mut(Vec::clear);
    let still = tokens::MotionPairs::for_style(desk.settings.motion, cx.is_reduced_motion());
    crate::features::sync_view_env(desk, still.reduced, cx);
    let base = window(desk, cx);
    let root = rune_kit::root(base, KIT_LAYER.with_borrow_mut(std::mem::take));
    // Under Reduce Motion (or the Off style) every change in a desktop
    // window lands in its frame, the ones on Rune's own default springs
    // too, not just the tokens' (`motion::gate`). A phone keeps a toast's
    // reading place by its exit, so it lands through the tokens alone.
    if still.reduced && desk.phone.is_none() {
        root.instant_changes()
    } else {
        root
    }
}

/// What every run of the view sets on `cx`, the phone's included.
fn wire(t: &Tokens, cx: &mut Cx<Desk>) {
    let text = t.roles.text.text.paint();
    // Native fields inherit a readable caret and selection in light themes too.
    cx.foreground(text);
    // On Linux, where Rune draws the window's own frame (GNOME), its caption
    // buttons take the theme's ink.
    cx.caption_color(text);
    let ring = t.space.focus_ring;
    cx.focus_ring(ring.width, ring.offset, t.roles.border.focus.paint());
    cx.help_look(tooltip(t));
    cx.titlebar_height(t.space.titlebar_h);
    // Every press target points: a row, tab, heading or icon with a press
    // handler that sets no cursor of its own shows the pointer hand, and a
    // disabled one the arrow. A terminal keeps its I-beam (`panes.rs`).
    cx.press_cursor(rune::Cursor::Pointer);
    // `cx.web_focus()` (every pressable a Tab stop) stays off: it
    // moves a modal's first focus and focuses controls on press, which
    // changes Settings search and the context menu's keyboard walk
    // (DEVELOP.md, "Kit deviations"). Rows and kit controls are focusable.
}

fn window(desk: &Desk, cx: &mut Cx<Desk>) -> El {
    let dark = crate::theme::system_dark(cx.system_dark());
    desk.follow_appearance(dark);
    let t = Tokens::for_window(desk, cx);
    wire(&t, cx);
    desk.watch_focus(cx);
    // Under Rune's own host, pairing and the saved computers cover the
    // phone until a computer is open (`crate::handset`).
    if let Some(shell) = crate::handset::showing(desk) {
        return crate::handset::view(desk, shell, cx);
    }
    if desk.phone.is_some() {
        return phone::view(desk, cx);
    }
    cx.zoom(desk.ui_zoom());
    let p = &*t;
    let s = &t.space;
    // `titlebar_inset` is the traffic lights' width; zero when the system
    // draws its own titlebar.
    let chrome = desktop_chrome(desk, cx);
    let band = if chrome.height > 0.0 {
        s.titlebar_h.max(chrome.height)
    } else {
        s.s3
    };
    if desk.bare.is_some() || desk.quick.is_some() {
        return bare(desk, p, chrome.height > 0.0, band, cx);
    }
    let flush = desk.flush();
    let [left, right] = stage_gutters(desk, s);
    let main = row()
        .key("main")
        .w_full()
        .h_full()
        .child(sidebar_host(desk, p, chrome))
        .child(
            col()
                .grow(1.0)
                .h_full()
                .min_w(0.0)
                .min_h(0.0)
                // Flush, the band and the pane are one surface: the
                // terminal's ground under both, the card's gutters, rim
                // and lift gone (`Desk::flush`).
                .fill(if flush {
                    t.roles.layer.ground.paint()
                } else {
                    rune::Color::TRANSPARENT
                })
                .token_motion(stage_spring(desk, &t))
                .children(status::top(desk, p, chrome))
                .child(
                    col()
                        .grow(1.0)
                        .w_full()
                        .min_w(0.0)
                        .min_h(0.0)
                        .pl(left)
                        .pr(right)
                        .pb(right)
                        .child(
                            // What floats here never takes rows from a terminal.
                            col()
                                .key("stage")
                                .role("main")
                                .label("Panes")
                                .grow(1.0)
                                .w_full()
                                .min_w(0.0)
                                .min_h(0.0)
                                .child(onboarding::stage(desk, p, cx))
                                .children(status::confirm_bar(desk, p))
                                .children(which_key::view(desk, p))
                                .children(overlay::toast(desk, p)),
                        ),
                )
                .children(status::tab_row(
                    desk,
                    p,
                    TabBar::Bottom,
                    [0.0, s.titlebar_h],
                ))
                 .children(status::hover_toolbar(desk, p, chrome)),
        )
        // Over both sides of the sidebar's edge, so after the stage.
        .children(sidebar::edge::grip(desk, p));
    // No root paste hook: it would read the clipboard before anything here
    // saw the key. ⌘V and Edit ▸ Paste come to `Desk::key` instead, which
    // answers to the modal and keeps the terminal asked for.
    let root = ground(el().w_full().h_full(), desk.glass(), &t)
        .on_layout(|d: &mut Desk, rect| d.window_laid_out([rect[2], rect[3]]))
        // The dither plate on the ground, under the chrome and panes:
        // the texture language the themes and the site share (`texture`).
        .children(texture::plate(p, desk.window_w, desk.window_height()))
        .child(main);
    crate::features::overlays(desk, p, cx);
    floating(root, desk, p, band, cx)
}

fn desktop_chrome(desk: &Desk, cx: &Cx<Desk>) -> rune::ChromeInsets {
    // Rune reports the insets in view points at the current zoom. AppKit's
    // traffic lights sit at a fixed window position, even with no custom band.
    let mut chrome = cx.chrome_insets();
    let lights = cx.titlebar_inset();
    chrome.leading = chrome.leading.max(lights);
    if lights > 0.0 {
        let bottom = crate::TRAFFIC_LIGHT_TOP + rune::Chrome::TRAFFIC_LIGHT;
        chrome.height = chrome.height.max(bottom / desk.ui_zoom());
    }
    chrome
}

/// The sidebar's spring: the drawer's, settling without a bounce as it
/// folds away.
fn drawer_spring(desk: &Desk, t: &Tokens) -> rune::Spring {
    if desk.sidebar_shown() {
        t.motion.drawer.enter
    } else {
        t.motion.drawer.exit
    }
}

/// What the panes and their chrome move on. A focus, a split, a closed
/// pane or a tab moves on the stage's spring (`motion::stage`); only while the sidebar
/// docks or leaves, or the tabs' own row opens or closes, do they ride the
/// drawer spring, so a fold moves the drawer, the gutters and the panes as
/// one and a pane's far edge never runs past the window or short of it.
fn stage_spring(desk: &Desk, t: &Tokens) -> rune::Spring {
    if desk.sidebar_moving() {
        drawer_spring(desk, t)
    } else if desk.tab_strip_moving() {
        // The tabs' own row opening (or closing) pushes the panes.
        if desk.has_tab_strip() {
            t.motion.drawer.enter
        } else {
            t.motion.drawer.exit
        }
    } else {
        motion::stage(t)
    }
}

fn sidebar_host(desk: &Desk, t: &Tokens, chrome: rune::ChromeInsets) -> El {
    let s = &t.space;
    let band = s.titlebar_h.max(chrome.height);
    let host = el()
        .key("sidebar-host")
        // A landmark Focus Next Region (⌃F6) and a reader's rotor reach.
        .role("navigation")
        .label("Sessions")
        .w(if desk.sidebar_shown() {
            desk.sidebar_width()
        } else {
            0.0
        })
        .clip_rounded(0.0)
        // The sidebar keeps its open width as the drawer moves and rides
        // its trailing edge, so it slides out whole and back in, never
        // squeezed or cut off mid-row; host and body share the spring.
        .justify_end()
        .token_motion(drawer_spring(desk, t))
        .on_key(|d: &mut Desk, event, tx| {
            if event.key != rune::Key::Escape {
                return false;
            }
            d.sidebar_peek = false;
            tx.blur();
            true
        });
    // A zero-width host must leave neither keyboard nor mouse targets.
    let host = if desk.sidebar_shown() {
        host
    } else {
        host.inert()
    };
    if !desk.sidebar_narrow() {
        return host
            .h_full()
            .child(sidebar::view(desk, t, band, chrome.leading));
    }
    // Keep the toolbar and window controls uncovered. The rail owns its
    // background so a press there cannot land on a terminal underneath.
    host.pin(Some(0.0), Some(band), None, Some(0.0))
        .paint_order(1)
        .fill(t.roles.layer.sidebar.paint())
        .on_layout_tx(|d: &mut Desk, rect, tx| {
            d.connection.reorder.sidebar_peek = rect;
            tx.live_only();
        })
        .on_background_press(|_: &mut Desk| {})
        .child(sidebar::view(desk, t, s.titlebar_h, 0.0))
        .child(
            el().pin(None, Some(0.0), Some(0.0), Some(0.0))
                .w(s.hairline)
                .fill(t.roles.border.base.paint())
                .inert(),
        )
}

/// The window's ground: the sidebar layer, or at `glass` above 0 the
/// system's Liquid Glass under that layer as a tint, thinned as glass rises
/// down to the verified floor. The material replaces a node's own
/// fill, so the tint is its first child. Increased contrast, reduce
/// transparency and forced colours draw it opaque.
fn ground(root: El, glass: f32, t: &Tokens) -> El {
    glassed(root, t.roles.layer.sidebar.paint(), glass, t)
}

/// `root` filled with `tint`, or the system's glass under `tint` at the
/// alpha the `glass` fraction gives (`Tokens::glass_tint_alpha`), composed
/// blend-correct (`Tokens::alpha`).
fn glassed(root: El, tint: rune::Color, glass: f32, t: &Tokens) -> El {
    let alpha = t.glass_tint_alpha(glass);
    if alpha >= 1.0 {
        return root.fill(tint);
    }
    root.system_material(rune::SystemMaterial::Glass)
        .child(el().cover().fill(t.alpha(tint, alpha)).inert())
}

/// The kit's tooltip on the overlay layer at the menu radius, its chord in
/// keycaps, on every platform.
fn tooltip(t: &Tokens) -> rune::HelpLook {
    rune_kit::TooltipStyle::from_kit(&t.kit, rune_kit::TooltipAppearance::Compact)
        .radius(t.radius.md)
        .fill(t.roles.layer.overlay.paint())
        .help_look()
}

/// What floats over the window: banners, cards, sheets and menus.
fn floating(root: El, desk: &Desk, p: &Tokens, band: f32, cx: &Cx<Desk>) -> El {
    let root = root
        .on_key(|d: &mut Desk, event, _| d.heard_key(event))
        .children(status::banner(desk, p))
        .children(updates::card(desk, p, band));
    floating_surfaces(root, desk, p, band, cx)
}

/// Paint exactly the ordering that determines keyboard, IME and paste
/// ownership.
fn floating_surfaces(mut root: El, desk: &Desk, p: &Tokens, top: f32, cx: &Cx<Desk>) -> El {
    for surface in desk.surfaces() {
        // A desktop's Inbox dims the window beside its drawer, not around
        // it, so the drawer leaves by its own slide (`inbox::dim`).
        if surface == Surface::Inbox && desk.phone.is_none() {
            root = root.child(inbox::dim(p));
        }
        root = root.children(surface_view(surface, desk, p, top, cx));
    }
    root
}

fn surface_view(surface: Surface, desk: &Desk, p: &Tokens, top: f32, cx: &Cx<Desk>) -> Option<El> {
    match surface {
        Surface::RawRelaunch => archived_relaunch::view(desk, p),
        Surface::PhoneNavigation | Surface::PhonePull => phone::navigation::view(desk, top),
        Surface::Inbox => Some(inbox::view(desk, p, top)),
        Surface::Galaxy => {
            // A child of the view: the view is modal, so anything beside it is inert.
            let right = cx.chrome_insets().trailing;
            Some(galaxy::view(desk, p).child(playground::esc_chip(p, Desk::close_galaxy, right)))
        }
        // A phone's Settings is already painted in its stage, not a scrim.
        Surface::Settings => desk.phone.is_none().then(|| settings::view(desk, p)),
        Surface::Machines => machines::sheet(desk, p),
        Surface::News => Some(news::view(desk, p)),
        Surface::FeatureSheet => crate::features::sheet(desk, p),
        Surface::Popup => popup::view(desk, p),
        Surface::Rename => tabs::rename_sheet(desk, p),
        Surface::Chief => Some(chief::view(desk, p)),
        // A phone's page starts under its top inset; a desktop's panel
        // finds its own drop.
        Surface::Palette => Some(palette::view(desk, p, top)),
        // A terminal's or a tab's menu at the pointer; it mounts itself in
        // the kit layer (`kit_overlay`).
        Surface::ContextMenu => desk
            .pointer
            .menu
            .map(|at| palette::context_menu(desk, at, p)),
        // The toasts are drawn in the stage, clear of the live pill
        // (`overlay::toast`).
        Surface::Toasts => None,
    }
}

/// The bare window: the pane edge to edge under a band the traffic lights
/// and a drag can use, with the same sheets over it.
fn bare(desk: &Desk, p: &Tokens, native_band: bool, band_h: f32, cx: &mut Cx<Desk>) -> El {
    let band = el()
        .key("titlebar")
        .w_full()
        .h(if native_band { band_h } else { 0.0 })
        .window_drag();
    let stage = col()
        .key("stage")
        .grow(1.0)
        .w_full()
        .min_w(0.0)
        .min_h(0.0)
        .child(panes::view(desk, p, cx))
        .children(status::confirm_bar(desk, p))
        .children(which_key::view(desk, p))
        .children(overlay::toast(desk, p));
    let main = col().key("main").w_full().h_full().child(band).child(stage);
    let fill = panes::bare_ground(desk, p);
    if fill != p.roles.layer.ground.paint() {
        // On platforms where Rune draws the caption buttons, keep them
        // readable even if the terminal program overrides the theme.
        cx.caption_color(crate::theme::on_fill(fill));
    }
    let root = el().w_full().h_full().fill(fill).child(main);
    floating(root, desk, p, band_h, cx)
}

#[cfg(test)]
mod test_support;

#[cfg(test)]
pub(crate) use test_support::{
    element, glass_panels, keyed, offscreen, offscreen_as_app, offscreen_as_app_with_renderer,
    seen, shows,
};

#[cfg(test)]
mod tests;
