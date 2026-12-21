//! Appearance's Ground rows: what the window's chrome sits on, and the
//! picture the Image ground draws.

use super::{Category, Choice, Desk, El, Row, Spec, Tokens, desktop_only};
use crate::desk::Ground;

pub(super) const GROUND: Spec = Spec {
    category: Category::Appearance,
    title: "Ground",
    detail: |_| {
        "What the sidebar and title bar sit on: the theme's colour, a gradient of it, or a \
         picture. Liquid Glass shows instead when it is on."
    },
    aliases: "background wallpaper backdrop gradient image picture flat solid texture",
    shown: desktop_only,
    managed: |d| d.file.ground.is_some(),
    row: Row::Choice(Choice {
        key: "settings-ground",
        value: Desk::ground_label,
        options: |_| {
            (Ground::ALL.iter())
                .map(|ground| (ground.id().to_owned(), ground.title().to_owned()))
                .collect()
        },
        current: |d| d.settings.ground.id().to_owned(),
        pick: |d, id| d.set_ground(Ground::from_id(id)),
    }),
};

pub(super) const GROUND_PICTURE: Spec = Spec {
    category: Category::Appearance,
    title: "Ground picture",
    detail: |_| "The picture the Image ground draws, scaled to cover the window.",
    aliases: "background wallpaper backdrop image picture photo choose file",
    shown: |d| desktop_only(d) && d.settings.ground == Ground::Image,
    managed: |d| d.file.ground_image.is_some(),
    row: Row::Own {
        value: picture_name,
        view: picture_row,
    },
};

/// The picture's file name, or the invitation to pick one.
fn picture_name(desk: &Desk) -> String {
    std::path::Path::new(&desk.settings.ground_image)
        .file_name()
        .and_then(|name| name.to_str())
        .map_or_else(|| "Choose\u{2026}".to_owned(), str::to_owned)
}

fn picture_row(spec: &Spec, desk: &Desk, t: &Tokens) -> El {
    let name = picture_name(desk);
    let row = spec
        .link_row("settings-ground-picture", &name, desk, t)
        .disclosure()
        .on_press_tx(Desk::choose_ground_image)
        .build(t);
    row.a11y_value(name)
}
