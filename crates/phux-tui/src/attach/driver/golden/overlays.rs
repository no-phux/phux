//! The same for what covers the panes: the key list, menus and questions,
//! each drawn over an empty screen.

use std::collections::BTreeMap;

use phux_protocol::input::key::PhysicalKey;
use ratatui::layout::Rect;

use super::*;
use crate::attach::open_url::{OpenUrlOverlay, SharedOpenUrls};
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
pub(super) fn keys() -> Outcome<Frames> {
    let config = parse_with_defaults("", std::path::Path::new("golden.toml"))?;
    let theme = Theme::default();
    let keys = &config.keybindings;
    let rows = legend(keys)
        .into_iter()
        .map(|row| format!("{}|{}|{}", row.group, row.keys.join(" "), row.label))
        .collect();
    let which = WhichKeyOverlay::from_config(keys, &theme);
    Ok(vec![
        ("keys", rows),
        ("which_key", drawn(&which, 130, 24)),
        ("which_key_small", drawn(&which, 80, 12)),
    ])
}

pub(super) fn boxes() -> Outcome<Frames> {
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
    let keys = parse_with_defaults("", std::path::Path::new("golden.toml"))?;
    let card = ToastOverlay::passthrough(
        crate::attach::onboarding::ONBOARDING_TITLE,
        crate::attach::onboarding::hint_lines(Some(&keys.keybindings), true),
        &theme,
    );
    Ok(vec![
        ("menu_filtered", drawn(&menu(6, "pane", &theme), 70, 20)),
        ("menu_long", drawn(&menu(30, "", &theme), 60, 14)),
        ("prompt", drawn(&name, 80, 12)),
        ("prompt_empty", drawn(&empty, 80, 12)),
        ("card", drawn(&card, 70, 16)),
        ("confirm", drawn(&kill, 80, 12)),
    ])
}

/// A pane's request to open a link, whole and scrolled, and a prompt that
/// starts with all of its text selected.
pub(super) fn asks() -> Outcome<Frames> {
    let theme = Theme::default();
    let ask = |url: &str| -> Outcome<OpenUrlOverlay> {
        let link = phux_config::open_url::WebLink::parse(url).map_err(|_| "no link")?;
        Ok(OpenUrlOverlay::new(
            (ResourceId::local(2), 1, link),
            ("devbox", "work", None),
            SharedOpenUrls::default(),
            std::time::Instant::now(),
            &theme,
        ))
    };
    let short = ask("https://example.com/a/page?q=1")?;
    let mut long = ask(&format!("https://example.com/{}", "0123456789".repeat(40)))?;
    // The first paint tells it how far it can scroll.
    let _ = drawn(&long, 60, 10);
    for _ in 0..3 {
        long.handle_key(&crate::test_util::press(PhysicalKey::ArrowDown));
    }
    let rename = PromptOverlay::rename_window("edit", &theme);
    Ok(vec![
        ("link", drawn(&short, 80, 14)),
        ("link_long", drawn(&long, 60, 10)),
        ("rename", drawn(&rename, 80, 12)),
    ])
}
