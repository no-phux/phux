//! The tab strip, shown from the first tab while the sidebar is folded,
//! headed then by the session menu ([`session_menu`]), and the
//! rename dialog. Roomy tabs lead with the tile their sidebar row has.
//!
//! Tabs are phux's own (OWN), on tokens: phux keeps `tab-N`, `Grab::Tab`,
//! the menus and identity marks instead of kit `TabStrip`'s keys and busy dots.

use crate::addressable::Addressable;
use crate::ui::tokens::layout::TABS;
use phux_design::tokens::{SPACE, Space};
use phux_protocol::ids::ResourceId;
use rune::{El, row, text, text_input};
use rune_kit::{Button, ButtonVariant, Dialog};
use std::collections::HashMap;

use super::controls::{return_to_terminal_on_click, terminal_icon_press};
use super::item::Item;
use super::rows::selection_slot;
use super::state_marks::face;
use super::{
    CloseAt, Cover, Paint, Pressable, Tokens, close_button, element_keys, icons, motion, tip,
    under_pointer, until_pointer,
};
use crate::activity::Mark;
use crate::desk::{Desk, Grab, Renaming, Stance, Tab};
#[cfg(test)]
use crate::keys;
use crate::keys::{Keymap, Shortcut};

/// How tabs share the bar, in points on the 4 point grid.
#[derive(Debug, Clone, Copy)]
struct Fit {
    /// The widest a tab grows, and the least room budgeted for its name.
    widest: f32,
    narrowest: f32,
    /// The active tab stays readable however many crowd it.
    active_least: f32,
    /// The gap a divider stands in, and the new-tab button after the strip.
    between: f32,
    after: f32,
    /// Narrower than this, a resting tab is its name alone: no chord, and
    /// no close button waiting under the pointer for room the name needs.
    roomy: f32,
}

impl Fit {
    const fn of(s: &Space) -> Self {
        Self {
            widest: TABS.widest,
            narrowest: TABS.label_least,
            active_least: TABS.active_least,
            between: s.s1,
            after: s.pointer_min + s.s1,
            roomy: TABS.roomy,
        }
    }

    /// A resting tab's share of `room` points among `count`, never past the
    /// widest. The active tab keeps its least first, and the strip scrolls
    /// once the others reach their label budget. Before layout, tabs can
    /// take their natural width up to the usual cap.
    fn share(self, room: f32, count: usize) -> f32 {
        if room <= 0.0 || count == 0 {
            return self.widest;
        }
        let rest = count.saturating_sub(1) as f32;
        let free = room - self.after - self.between * rest;
        let even = free / count as f32;
        if even >= self.active_least || rest == 0.0 {
            return even.clamp(self.narrowest, self.widest);
        }
        ((free - self.active_least) / rest).clamp(self.narrowest, self.widest)
    }

    fn capacity(self, room: f32) -> f32 {
        if room <= 0.0 {
            return self.widest;
        }
        (room - self.after).clamp(SPACE.pointer_min, self.widest)
    }
}

const FIT: Fit = Fit::of(&SPACE);

/// The chord that reaches the tab at `index`, where the platform writes
/// chords short enough to sit in a tab (⌘1; `Ctrl+Shift+1` waits in the
/// tooltip).
fn chord(keys: &Keymap, index: usize) -> Option<String> {
    let n = u8::try_from(index).ok().filter(|i| *i < 9)?;
    let hint = keys.hint(Shortcut::Tab(n));
    (hint.chars().count() <= 3).then_some(hint)
}

/// The tab's trailing slot: its chord at rest and its close button under the
/// pointer, in the same place so neither moves the name. The active tab
/// always shows its close.
fn trailing(keys: &Keymap, index: usize, tab: &Tab, width: f32, t: &Tokens) -> Option<El> {
    let active = tab.active;
    if !active && !tab.locked && width < FIT.roomy {
        return None;
    }
    let slot = t.icon.button.sm;
    let dim = t.roles.text.dim.paint();
    // A locked tab has no close to offer: its lock sits where close would.
    if tab.locked {
        let lock = rune::icon(&icons::LOCK, t.icon.size.xs)
            .color(dim)
            .a11y_hidden();
        let lock = rune::el().size(slot, slot).center().child(lock);
        return Some(lock.help("Locked: unlock it to close it"));
    }
    // Pointer only: the strip's arrows select what they reach, and ⌘W
    // closes the tab from the keyboard.
    let id = tab.id;
    let close = close_button(
        element_keys::tab_close(index),
        "Close tab",
        CloseAt::Tab,
        t,
        move |d: &mut Desk| d.close_tab_id(id),
    );
    let close = dismiss_preview_on_close(id, close);
    // The shortcut closes the active tab, not the one under the pointer.
    if active {
        return Some(tip(keys, close, "Close tab", Shortcut::CloseTab));
    }
    let hint = chord(keys, index).map(|hint| {
        until_pointer(
            text(hint)
                .font(t.ty.caption)
                .color(t.roles.text.faint.paint()),
        )
        .a11y_hidden()
    });
    Some(
        row()
            .h(slot)
            .min_w(slot)
            .items_center()
            .justify_end()
            .children(hint)
            .child(under_pointer(close.pin(None, Some(0.0), Some(0.0), None))),
    )
}

/// Reaching for a tab's close sends its hover preview away instead of
/// letting a resting pointer pop the card under the control it is about
/// to press.
fn dismiss_preview_on_close(id: [u8; 16], close: El) -> El {
    close.on_hover_change(move |d: &mut Desk, over, _| {
        if over {
            d.hold_tab_preview(id);
        }
    })
}

/// The tab's tile: the agent working in it, the first one of a split, or
/// the prompt; badged with its loudest state. The sidebar's rows lead with
/// the same tile, from the same [`Item`].
fn lead(desk: &Desk, item: Option<&Item<'_>>, loud: Mark, t: &Tokens) -> El {
    let (identity, mark, members) = item.map_or_else(
        || {
            (
                crate::addressable::Identity::kind(phux_protocol::ids::ResourceKind::Unknown {
                    tag: 0,
                }),
                Mark::None,
                0,
            )
        },
        |item| {
            (
                item.lead(&desk.activities).presentation(desk).identity,
                loud,
                item.members().len(),
            )
        },
    );
    // The strip stands on the sidebar layer; the tile's badge ring and
    // stacked edges take that ground, as a sidebar row's do.
    super::tile::tile(&identity, mark, members, t.roles.layer.sidebar.paint(), t)
}

/// What a tab is called, looking its lead resource up through `find`.
fn navigation_label_by<'a>(
    desk: &Desk,
    tab: &Tab,
    find: impl FnOnce(&ResourceId) -> Option<&'a Addressable>,
) -> String {
    if let Some(name) = tab.given_name() {
        return name.to_owned();
    }
    desk.tab_focus(tab)
        .or_else(|| tab.resources.first())
        .and_then(find)
        .map_or_else(|| desk.tab_label(tab), |r| r.presentation(desk).name)
}

/// What a tab is called on every form's strip: its given name, else its
/// focused pane's. The glyph is already in the identity surface. Keep the
/// tab's authoritative given/remembered name, without changing the
/// palette/window-title contract.
pub(in crate::ui) fn navigation_label(
    desk: &Desk,
    tab: &Tab,
    all: &HashMap<&ResourceId, &Addressable>,
) -> String {
    navigation_label_by(desk, tab, |id| all.get(id).copied())
}

/// What a live tab answers to: select, rename, its menu and a drag. A
/// pointer resting on it brings its preview, which any of these sends
/// away (`preview`).
fn handled(base: El, index: usize, id: [u8; 16], grab: Grab) -> El {
    base.on_hover_change(move |d: &mut Desk, over, tx| d.hover_tab(id, over, tx))
        .on_press(move |d: &mut Desk, tx: &mut rune::Tx| {
            d.hold_tab_preview(id);
            let tab = d.shown_tab();
            d.click_tab(index, tx.press_point().is_some());
            d.land_tab_change(tab, tx);
            return_to_terminal_on_click(tx);
        })
        // Each press of a double click ran `click_tab`; the tab renamed
        // is the one shown.
        .on_double_press(move |d: &mut Desk| {
            d.select_tab(index);
            d.rename_tab(index);
        })
        .on_secondary_press_local(move |d: &mut Desk, event, _| {
            d.hold_tab_preview(id);
            d.open_tab_menu(index, event.window());
        })
        // Its moves and its drop animate: the tabs it passes step aside
        // on their spring while it follows the pointer exactly.
        .on_drag(move |d: &mut Desk, drag, tx| {
            d.hold_tab_preview(id);
            d.drag_reorder(grab, drag);
            if drag.phase != rune::Phase::Down {
                tx.animated();
            }
        })
        .on_layout_tx(move |d: &mut Desk, rect, tx| {
            d.tab_laid_out(index, rect);
            tx.live_only();
        })
}

/// A tab's actions for assistive technology: rename, a place left or
/// right among `count` tabs (the drag's move), and close unless it is
/// locked. The phone's tab pills offer the same.
pub(super) fn actions(base: El, index: usize, count: usize, tab: &Tab) -> El {
    let base = base.a11y_action("rename", "Rename tab", move |d: &mut Desk, _| {
        d.select_tab(index);
        d.rename_tab(index);
    });
    let base = if index > 0 {
        base.a11y_action("move-left", "Move tab left", move |d: &mut Desk, tx| {
            d.move_tab_by(index, -1, tx);
        })
    } else {
        base
    };
    let base = if index + 1 < count {
        base.a11y_action("move-right", "Move tab right", move |d: &mut Desk, tx| {
            d.move_tab_by(index, 1, tx);
        })
    } else {
        base
    };
    if tab.locked {
        return base;
    }
    let id = tab.id;
    base.a11y_action("close", "Close tab", move |d: &mut Desk, _| {
        d.close_tab_id(id);
    })
}

fn tab_name(label: &str, active: bool, t: &Tokens) -> El {
    let ink = if active {
        t.roles.text.text
    } else {
        t.roles.text.dim
    };
    // One weight, selected or not: a heavier name would rewrap and widen
    // the tab as the selection reaches it. Its ink cross-fades instead.
    let name = text(label.to_owned())
        .font(t.ty.label)
        .color(ink.paint())
        // A long name fades out, as a browser's does: no ellipsis taking
        // letters from a narrow tab.
        .truncate_fade_width(1.2)
        .a11y_hidden();
    if active {
        name
    } else {
        name.group_color(t.roles.text.text.paint())
    }
}

fn tab(
    desk: &Desk,
    tab: &Tab,
    index: usize,
    width: f32,
    t: &Tokens,
    all: &HashMap<&ResourceId, &Addressable>,
) -> El {
    let s = &t.space;
    let item = Item::of_tab(tab, all);
    let loud = item
        .as_ref()
        .and_then(|item| item.loudest(&desk.activities));
    let activity = loud.map(|m| face(m, t));
    let mark = loud.unwrap_or(Mark::None);
    // Output nobody has seen and no louder mark: a quiet dot, as a
    // browser marks a background tab that changed.
    let unread = !tab.active
        && loud.is_none()
        && (item.as_ref())
            .is_some_and(|item| (item.members().iter()).any(|m| desk.activities.unseen(&m.id)));
    let label = navigation_label(desk, tab, all);
    let name = tab_name(&label, tab.active, t).grow(1.0).min_w(0.0);
    let capacity = FIT.capacity(desk.connection.tabs.room);
    let min_width = if tab.active {
        FIT.active_least.min(capacity)
    } else {
        s.pointer_min
    };
    let width = width.clamp(min_width, capacity);
    let roomy = width >= FIT.roomy;
    let grab = Grab::Tab(tab.id);
    // Addressed by its place (`tab-N`), as tests and automation reach it;
    // its slot below carries its identity. A tab that changes place mounts
    // here afresh, whole, inside the slot that slides it.
    let base = rune::el()
        .key(element_keys::tab(index))
        .transition(rune::Transition::none())
        // Its name, tile and close arrive with it, whole: a drop that
        // moves it remounts it in a commit that animates.
        .instant_entrances()
        .cursor(rune::Cursor::Pointer)
        .pressable(t)
        .h(s.pointer_min)
        .pl(if roomy { s.s2 } else { s.s1 })
        .pr(s.s1)
        .gap(s.s1)
        .radius(t.radius.xs)
        .continuous_corners()
        .items_center()
        .hover_group()
        .min_w(min_width)
        .max_w(width)
        .role("tab")
        .label(loud.map_or_else(
            || {
                if unread {
                    format!("{label}, new output")
                } else {
                    label.clone()
                }
            },
            |m| super::state_marks::spoken(&label, m, t),
        ))
        .focusable(true)
        .focus_selected(tab.active);
    // A tab is one control to a screen reader, so the close and rename
    // its pointer reaches inside it are its actions.
    let count = desk.connection.tabs.list.len();
    let base = actions(base, index, count, tab);
    let base = super::rows::inset_ring(handled(base, index, tab.id, grab), t);
    let base = preview::described(&desk.features.keys, base, &label, index);
    // In a compact tab the name takes the tile's room. Only a meaningful
    // activity mark still needs a glyph there.
    let lead = if roomy {
        Some(lead(desk, item.as_ref(), mark, t))
    } else {
        activity.map(|f| {
            rune::icon(f.icon, t.icon.size.xs)
                .color(f.ink)
                .a11y_hidden()
        })
    };
    let size = super::state_marks::dot_size(t);
    let dot = unread.then(|| {
        (rune::el()
            .key("tab-unread")
            .size(size, size)
            .radius(size / 2.0))
        .fill(t.roles.text.dim.paint())
        .a11y_hidden()
    });
    let face = base
        .children(lead)
        .child(name)
        .children(dot)
        .children(trailing(&desk.features.keys, index, tab, width, t));
    // The tab's identity: keyed by its id, so closing or moving another
    // slides it to its new place rather than relabelling it in its old
    // one, and it grows in and shrinks out of the strip. The selection
    // slides here from the tab that had it, and lifts with it in a drag.
    row()
        .key(element_keys::tab_slot(&tab.id))
        .radius(t.radius.xs)
        .continuous_corners()
        .items_center()
        .transition(motion::tuck(t))
        .child(selection_slot(tab.active, "tab-selection", t.radius.xs, t))
        .child(face)
}

/// The hairline before the tab `before`, between two resting tabs. Beside
/// the active tab it keeps its room and fades out as the selection
/// arrives, so the row never shifts as the tab moves. Keyed by the tab
/// after it, it goes where that tab goes.
fn divider(before: &[u8; 16], shown: bool, t: &Tokens) -> El {
    let line = rune::el()
        .key("line")
        .w(t.space.hairline)
        .h(t.space.s2)
        .fill(t.roles.border.muted.paint())
        .opacity(if shown { 1.0 } else { 0.0 })
        .opacity_motion(t.motion.select.enter);
    rune::el()
        .key(element_keys::tab_divider(before))
        .w(FIT.between)
        .h(t.space.pointer_min)
        .center()
        .a11y_hidden()
        .transition(motion::tuck(t))
        .child(line)
}

pub(super) fn strip(desk: &Desk, ink: &Tokens) -> Option<El> {
    let t = ink;
    let tabs = &desk.connection.tabs.list;
    if !desk.has_tab_strip() {
        return None;
    }
    let room = desk.connection.tabs.room;
    let resources = desk.addressable();
    let all = resources.iter().map(|r| (&r.id, r)).collect();
    let sessions = session_menu::view(desk, t, &all);
    let mut budget = room;
    if let Some((_, wide)) = &sessions {
        budget -= wide + t.space.s1;
    }
    // Measure against the tabs' own budget, not the whole strip: the
    // folded session menu can make tabs compact before the raw strip does.
    let finder = finder::button(desk, t, budget, tabs.len());
    if finder.is_some() {
        budget -= FIT.after;
    }
    let width = FIT.share(budget, tabs.len());
    // A tab held follows the pointer along the strip and the ones it
    // passes step aside, as the sidebar's rows do (`desk::Lift`).
    let lift = desk.lift(FIT.between);
    let carrying = lift.as_ref().is_some_and(crate::desk::Lift::carries_tab);
    let ground = t.roles.layer.sidebar.paint();
    // One Tab stop; the arrows move among the tabs and select as they go.
    let mut line = row()
        .key(Desk::TAB_STRIP)
        .role("tablist")
        .label("Tabs")
        .focus_group()
        .shrink()
        .min_w(0.0)
        .items_center()
        .scroll_x()
        .scroll_x_wheel(true)
        // At full tilt pass four compact labels a second, slow enough to
        // release on one rather than racing a whole page past the pointer.
        .scroll_drag_auto_scroll(
            rune::DragAutoScroll::default()
                .max_speed(FIT.narrowest * 4.0)
                .on_pointer_drag(true),
        )
        .scroll_edge_fade(t.space.s4)
        .scroll_margin(t.space.s4)
        .on_layout_tx(|d: &mut Desk, rect, tx| {
            d.tab_strip_laid_out(rect, tx);
            tx.live_only();
        });
    for (index, item) in tabs.iter().enumerate() {
        if index > 0 {
            // The hairlines step out of a carried tab's way.
            let beside_active = item.active || tabs[index - 1].active;
            line = line.child(divider(&item.id, !beside_active && !carrying, t));
        }
        let stance = (lift.as_ref()).map_or(Stance::Rest, |lift| lift.tab_stance(item.id));
        let slot = tab(desk, item, index, width, t, &all);
        line = line.child(motion::stance(slot, stance, true, ground, t));
    }
    preview::mount(desk, &all, t);
    Some(
        row()
            .shrink()
            .min_w(0.0)
            .gap(t.space.s1)
            .items_center()
            .children(sessions.map(|(menu, _)| menu))
            .child(line)
            .child(new_tab_button(desk, t))
            .children(finder),
    )
}

pub(super) fn new_tab_button(desk: &Desk, t: &Tokens) -> El {
    let add = terminal_icon_press(&icons::PLUS, "New tab", "tab-new", t, Desk::new_tab);
    tip(&desk.features.keys, add, "New tab", Shortcut::NewTerminal)
}

mod finder;
pub(crate) use finder::tab_hits;
mod preview;
mod rename;
mod session_menu;
pub(super) use rename::rename_sheet;

#[cfg(test)]
mod motion_tests;
#[cfg(test)]
mod preview_tests;
#[cfg(test)]
mod session_menu_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod unread_tests;
