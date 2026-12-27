//! What a tab is called and how it is marked, and the rename dialog.

use crate::addressable::Addressable;
use phux_protocol::ids::ResourceId;
use rune::{El, row, text_input};
use rune_kit::{Button, ButtonVariant};
use std::collections::HashMap;

use super::{Paint, Tokens};
use crate::desk::{Desk, Renaming, Tab};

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

mod finder;
pub(crate) use finder::tab_hits;
mod rename;
pub(super) use rename::rename_sheet;
