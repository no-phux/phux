//! The right-click menu over a pane, a tab or a sidebar session: the kit's
//! `context_menu`, sized to its longest row. What it offers is the desk's
//! (`Desk::context_entries`).

use rune::{El, PointerPress, el};
use rune_kit::{MenuEntry as KitEntry, MenuItem, context_menu as kit_menu};

use super::super::kit_overlay;
use super::super::tokens::Tokens;
use super::super::tokens::layout::OVERLAY;
use crate::desk::{Desk, MenuEntry, MenuRow};

/// The right-click menu (kit `context_menu`): it opens at the press, flips
/// to stay inside the window, takes the keyboard (arrows, Home and End,
/// Return, Escape) and gives focus back on close. A submenu opens on hover
/// or Right. The menu mounts in the kit layer; what this returns marks its
/// place.
pub(crate) fn context_menu(desk: &Desk, at: PointerPress, p: &Tokens) -> El {
    let t = p;
    let mut menu = kit_menu("context", el(), Some(at)).on_close(|d: &mut Desk| d.close_menu());
    let mut widest: f32 = 0.0;
    for entry in desk.context_entries() {
        match entry {
            MenuEntry::Separator => menu = menu.separator(),
            MenuEntry::Row(row) => {
                widest = widest.max(context_row_width(&row.title, &row.hint, t));
                menu = menu.item(context_item(row));
            }
            MenuEntry::Submenu(title, rows) => {
                // The row's chevron takes a chord's room.
                widest = widest.max(context_row_width(&title, "▸", t));
                let entries = (rows.into_iter())
                    .map(|row| KitEntry::item(context_item(row)))
                    .collect();
                let item = MenuItem::new(title)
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
/// list's inset, the row's padding, the label, a clear gap and the chord,
/// each in the face the kit sets them in.
fn context_row_width(title: &str, hint: &str, t: &Tokens) -> f32 {
    let ty = &t.kit.ty;
    let (label, _) = rune::text::measure(title, &[], ty.ui_compact, None);
    let chord = if hint.is_empty() {
        0.0
    } else {
        rune::text::measure(hint, &[], ty.small_medium, None).0 + t.space.s6
    };
    (label + chord + OVERLAY.menu_row_chrome).ceil()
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
