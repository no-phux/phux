//! Theme guidance follows the current form; the existing chooser owns preview.
use super::{Category, Desk, El, Row, Spec, Tokens, always, never, theme_name};

pub(super) const THEME: Spec = Spec {
    category: Category::Appearance,
    title: "Theme",
    detail: |_| "Tap a theme to keep it. Cancel restores the previous theme.",
    aliases: "colors colours appearance palette",
    shown: always,
    managed: never,
    row: Row::Own {
        value: theme_name,
        view,
    },
};

/// Back from the theme chooser returns the keyboard to the row that opened it.
fn view(spec: &Spec, desk: &Desk, t: &Tokens) -> El {
    let row = spec.link(
        "settings-theme",
        theme_name(desk),
        Desk::settings_themes,
        true,
        desk,
        t,
    );
    if desk.settings_ui.back_from_themes {
        return row.autofocus();
    }
    row
}
