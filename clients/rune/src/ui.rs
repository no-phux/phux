//! The window: the phone's pages over the terminal.

use std::cell::RefCell;
#[cfg(test)]
use std::rc::Rc;

use rune::{Cx, El};

use crate::desk::Desk;
use crate::desk::surfaces::Surface;

mod about;
pub(crate) use about::version_lines;
mod archived_relaunch;
mod badge;
mod controls;
#[cfg(feature = "opencode-view")]
pub(crate) use controls::card;
pub(crate) use controls::{
    Button, CloseAt, Cover, Field, Header, HeaderSize, Level, Note, Pressable, Room, Rule, Sheet,
    Size, button, centred_line, close_button, empty_state, error_line, form_type, grown, heading,
    icon_press, keep_from_pane, keycap, lifted, note, pane_chip, pane_tag, pressable, status_line,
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
mod overlay;
pub(crate) use inbox::item_key as inbox_item_key;
pub(crate) use overlay::key_hint;
mod palette;
mod pane_marks;
mod panes;
mod phone;
pub(crate) use phone::edge_color as phone_edge_color;
pub(crate) use phone::navigation::native_menu as phone_menu;
mod playground;
pub(crate) mod questions;
pub(crate) mod rows;
pub(crate) use rows::{ListRow, Rhythm};
mod settings;
mod sidebar;
pub(crate) use sidebar::session_fold as sidebar_session_fold;
mod spatial;
mod state_marks;
mod status;
mod tabs;
pub(crate) use tabs::tab_hits;
mod tile;
pub(crate) use tile::{PaneMode, pane_mode};
#[allow(clippy::disallowed_methods)] // owner path: the tokens' own raw values
pub(crate) mod tokens;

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
const fn terminal_padding() -> f32 {
    PHONE_PAD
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
    KIT_LAYER.with_borrow_mut(Vec::clear);
    let still = tokens::MotionPairs::for_style(desk.settings.motion, cx.is_reduced_motion());
    crate::features::sync_view_env(desk, still.reduced, cx);
    let base = window(desk, cx);
    let base = crate::features::root(desk, base, cx);
    let root = rune_kit::root(base, KIT_LAYER.with_borrow_mut(std::mem::take));
    // Under Reduce Motion (or the Off style) every change in a desktop
    // window lands in its frame, the ones on Rune's own default springs
    // too, not just the tokens' (`motion::gate`). A phone keeps a toast's
    // reading place by its exit, so it lands through the tokens alone.
    root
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
    phone::view(desk, cx)
}

/// The kit's tooltip on the overlay layer at the menu radius, its chord in
/// keycaps, on every platform.
fn tooltip(t: &Tokens) -> rune::HelpLook {
    rune_kit::TooltipStyle::from_kit(&t.kit, rune_kit::TooltipAppearance::Compact)
        .radius(t.radius.md)
        .fill(t.roles.layer.overlay.paint())
        .help_look()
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
        Surface::Machines => machines::sheet(desk, p),
        Surface::News => Some(news::view(desk, p)),
        Surface::FeatureSheet => crate::features::sheet(desk, p),
        Surface::Rename => tabs::rename_sheet(desk, p),
        // A phone's page starts under its top inset; a desktop's panel
        // finds its own drop.
        Surface::Palette => Some(palette::view(desk, p, top)),
        // A terminal's or a tab's menu at the pointer; it mounts itself in
        // the kit layer (`kit_overlay`).
        Surface::ContextMenu => desk
            .pointer
            .menu
            .map(|at| palette::context_menu(desk, at, p)),
        // Settings is painted in the phone's stage, and the toasts in its one
        // notification stack (`overlay::notices`).
        Surface::Settings | Surface::Toasts => None,
    }
}

#[cfg(test)]
mod test_support;

#[cfg(test)]
pub(crate) use test_support::{
    element, glass_panels, keyed, offscreen, offscreen_as_app, offscreen_as_app_with_renderer,
    seen, shows,
};
