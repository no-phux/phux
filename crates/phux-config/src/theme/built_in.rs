//! The themes phux has itself: the desktop app's, from the one design catalog
//! (`crates/phux-design/tokens/src/themes.json`).

use phux_design::{CatalogTheme, Rgb8};

use super::{Rgb, ThemeColors, ThemeError, ThemeMode, resolve};

const fn rgb(c: Rgb8) -> Rgb {
    Rgb {
        r: c.r,
        g: c.g,
        b: c.b,
    }
}

/// In the app's order.
pub(super) fn themes() -> impl Iterator<Item = &'static CatalogTheme> {
    phux_design::catalog().shipped("rune")
}

pub(super) fn load(name: &str) -> Result<ThemeColors, ThemeError> {
    let missing = || ThemeError::NotFound(name.to_owned());
    let theme = themes().find(|t| t.id == name).ok_or_else(missing)?;
    let ansi = theme.ansi.map(rgb);
    let accent = rgb(theme.accent.unwrap_or(theme.cursor));
    // The solver's own rule for a theme that names no selection.
    let mixed = || rgb(theme.bg).mix(accent, phux_design::Params::house().selection_mix);
    let mut colors = ansi
        .iter()
        .enumerate()
        .map(|(i, color)| (format!("color{i}"), *color))
        .chain([
            ("background".to_owned(), rgb(theme.bg)),
            ("foreground".to_owned(), rgb(theme.fg)),
            ("accent".to_owned(), accent),
            (
                "selection".to_owned(),
                theme.selection_bg.map_or_else(mixed, rgb),
            ),
        ])
        .collect();
    resolve(&mut colors).map_err(|_| missing())?;
    colors.insert("cursor".to_owned(), rgb(theme.cursor));
    Ok(ThemeColors {
        mode: if theme.dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        },
        colors,
        ansi: Some(ansi),
    })
}
