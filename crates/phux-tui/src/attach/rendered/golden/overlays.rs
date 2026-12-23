//! The same for what covers the panes: the key list, menus and questions,
//! each drawn over an empty screen.

use std::collections::BTreeMap;

use ratatui::layout::Rect;

use super::*;
use crate::attach::resolved;
use crate::render::overlay::RenderOverlay;
use crate::render::overlay::confirm::ConfirmOverlay;
use crate::render::overlay::prompt::PromptOverlay;
use crate::render::overlay::select_list::{SelectItem, SelectList};
use crate::render::overlay::toast::ToastOverlay;
use crate::render::overlay::which_key::{WhichKeyOverlay, legend};

fn drawn(overlay: &dyn RenderOverlay, cols: u16, rows: u16) -> Vec<String> {
    let area = Rect::new(0, 0, cols, rows);
    let mut buf = Buffer::empty(area);
    overlay.render(area, &mut buf);
    let mut frame = RenderedFrame::blank(cols, rows);
    overlay_buffer(&mut frame, &buf, (0, 0), false);
    lines(&frame)
}

fn menu(rows: usize, filter: &str, theme: &Theme) -> SelectList {
    let labels = [
        ("Split right", "%"),
        ("Split down", "\""),
        ("New tab", "c"),
        ("Rename tab", ","),
        ("Kill pane", "x"),
        ("Zoom pane", "z"),
    ];
    let items = labels
        .iter()
        .cycle()
        .take(rows)
        .map(|(label, keys)| {
            SelectItem::new(*label, resolved("new-tab", BTreeMap::new())).secondary(*keys)
        })
        .collect();
    let mut list = SelectList::new("Commands", items, theme);
    list.handle_paste(filter);
    list
}

/// The key list's rows as `group|keys|label`, then two frames of it.
pub(super) fn keys() -> Vec<(&'static str, Vec<String>)> {
    let config = parse_with_defaults("", std::path::Path::new("golden.toml")).expect("config");
    let theme = Theme::default();
    let keys = &config.keybindings;
    let rows = legend(keys)
        .into_iter()
        .map(|row| format!("{}|{}|{}", row.group, row.keys.join(" "), row.label))
        .collect();
    let which = WhichKeyOverlay::from_config(keys, &theme);
    vec![
        ("keys", rows),
        ("which_key", drawn(&which, 130, 24)),
        ("which_key_small", drawn(&which, 80, 12)),
    ]
}

pub(super) fn boxes() -> Vec<(&'static str, Vec<String>)> {
    let theme = Theme::default();
    let kill = ConfirmOverlay::destructive_action(
        "Kill pane",
        "Kill pane",
        vec!["End claude and what runs in it.".to_owned()],
        resolved("kill-pane", BTreeMap::new()),
        &theme,
    );
    let mut name = PromptOverlay::new_session(&theme);
    name.handle_paste("api");
    let empty = PromptOverlay::new_session(&theme);
    let keys = parse_with_defaults("", std::path::Path::new("golden.toml")).expect("config");
    let card = ToastOverlay::passthrough(
        crate::attach::onboarding::ONBOARDING_TITLE,
        crate::attach::onboarding::hint_lines(Some(&keys.keybindings), true),
        &theme,
    );
    vec![
        ("menu_filtered", drawn(&menu(6, "pane", &theme), 70, 20)),
        ("menu_long", drawn(&menu(30, "", &theme), 60, 14)),
        ("prompt", drawn(&name, 80, 12)),
        ("prompt_empty", drawn(&empty, 80, 12)),
        ("card", drawn(&card, 70, 16)),
        ("confirm", drawn(&kill, 80, 12)),
    ]
}
