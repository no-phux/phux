//! The right-click menu over a pane, a tab or a sidebar session: the kit's
//! `context_menu`, sized to its longest row. What it offers is the desk's
//! (`Desk::context_entries`).

use rune::{El, PointerPress, el};
use rune_kit::{MenuEntry as KitEntry, MenuItem, context_menu as kit_menu};

use super::super::kit_overlay;
use super::super::tokens::Tokens;
use super::super::tokens::layout::OVERLAY;
use crate::desk::{Desk, MenuEntry, MenuFor, MenuRow, RowTarget};

/// The right-click menu (kit `context_menu`): it opens at the press, flips
/// to stay inside the window, takes the keyboard (arrows, Home and End,
/// Return, Escape) and gives focus back on close. A submenu opens on hover
/// or Right. The menu mounts in the kit layer; what this returns marks its
/// place.
pub(crate) fn context_menu(desk: &Desk, at: PointerPress, t: &Tokens) -> El {
    let label = match desk.pointer.menu_for {
        MenuFor::Pane | MenuFor::Row(RowTarget::Pane(_), _) => "Pane actions",
        MenuFor::Tab(_) | MenuFor::Row(RowTarget::Tab(_), _) => "Tab actions",
        MenuFor::Session(_) => "Session actions",
    };
    let mut menu = kit_menu("context", el(), Some(at))
        .label(label)
        .on_close(|d: &mut Desk| d.close_menu());
    let entries = desk.context_entries();
    // The kit reserves the chevron column on every sibling, including
    // ordinary rows whose shortcut ends just before that column.
    let submenu = entries.iter().any(|e| matches!(e, MenuEntry::Submenu(..)));
    let mut widest: f32 = 0.0;
    for entry in entries {
        match entry {
            MenuEntry::Separator => menu = menu.separator(),
            MenuEntry::Row(row) => {
                widest = widest.max(context_row_width(&row.title, &row.hint, submenu, t));
                menu = menu.item(context_item(row));
            }
            MenuEntry::Submenu(title, rows) => {
                widest = widest.max(context_row_width(&title, "", submenu, t));
                // A submenu fits its own rows too, so a long session name
                // is not cut in a list sized only to its parent.
                let width = (rows.iter())
                    .map(|row| context_row_width(&row.title, &row.hint, false, t))
                    .fold(0.0_f32, f32::max);
                let entries = (rows.into_iter())
                    .map(|row| KitEntry::item(context_item(row)))
                    .collect();
                let item = MenuItem::new(title)
                    .submenu_min_width(width)
                    .submenu(entries, desk.pointer.submenu)
                    .on_submenu(|d: &mut Desk, open| d.pointer.submenu = open);
                menu = menu.item(item);
            }
        }
    }
    // The kit holds a menu at a fixed minimum and truncates labels to fit,
    // so "Screenshot to Terminal" read "Screenshot to…". Size it to its
    // longest row instead, as a native menu fits its items.
    let menu = menu.min_width(widest);
    let mut layer = Vec::new();
    let anchor = menu.build(&t.kit, &mut layer);
    for overlay in layer {
        kit_overlay(overlay);
    }
    anchor
}

/// The width a kit menu row needs to show `title` and `hint` whole: the
/// list's inset and the row's padding, its label, the chord when it has
/// one, and a trailing accessory column when the menu keeps one (`slot`:
/// a sibling opens a submenu, which reserves that column on every row).
/// The row's own gaps sit between each part, in the faces the kit sets.
fn context_row_width(title: &str, hint: &str, slot: bool, t: &Tokens) -> f32 {
    let ty = &t.kit.ty;
    let gap = t.space.s2;
    let label = rune::text::measure(title, &[], ty.ui_compact, None).0;
    let mut width = label + OVERLAY.menu_row_chrome;
    if slot {
        width += t.kit.text_size(t.space.s4) + 2.0 * gap;
    } else if !hint.is_empty() {
        width += 2.0 * gap;
    }
    if !hint.is_empty() {
        width += rune::text::measure(hint, &[], ty.small_medium, None).0;
        if slot {
            width += gap;
        }
    }
    width.ceil()
}

fn context_item(row: MenuRow) -> MenuItem {
    let pick = row.pick;
    let item = MenuItem::new(row.title)
        .danger(row.danger)
        .disabled(row.disabled)
        .on_select_tx(move |d: &mut Desk, tx| d.context_pick(pick, tx));
    if row.hint.is_empty() {
        item
    } else {
        item.shortcut(row.hint)
    }
}
