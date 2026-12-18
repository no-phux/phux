//! `OpenCode` theme files (`.json`), terminal or desktop: the shared
//! importer (`phux_config::theme::opencode`) turns one into a palette per
//! mode, and this reads each as a theme. A file with both modes is two
//! themes, the light one named with `-light`.

use phux_config::theme::{ANSI16_KEYS, ThemeMode, opencode};

use super::Theme;
use super::builtin::required;
use super::ghostty::{hex, lines};

/// The themes in an `OpenCode` file, each with the suffix its name takes.
/// None for a file that isn't one.
pub(super) fn parse(text: &str) -> Vec<(&'static str, Theme)> {
    let Ok(modes) = opencode::colors_toml(text) else {
        return Vec::new();
    };
    let split = modes.len() > 1;
    modes
        .iter()
        .filter_map(|(mode, colors)| {
            let dark = *mode == ThemeMode::Dark;
            let suffix = if split && !dark { "-light" } else { "" };
            Some((suffix, theme(dark, colors)?))
        })
        .collect()
}

/// The theme a mode's palette makes. A slot the file leaves out keeps the
/// house fallback's colour, and a bright slot its plain one.
fn theme(dark: bool, colors: &str) -> Option<Theme> {
    let named = |name: &str| {
        lines(colors)
            .filter(|(key, _)| *key == name)
            .find_map(|(_, value)| hex(value))
    };
    let (background, foreground) = (named("background")?, named("foreground")?);
    let base = required(if dark {
        "catppuccin-mocha"
    } else {
        "catppuccin-latte"
    });
    let mut ansi = base.ansi;
    for (slot, key) in ansi.iter_mut().zip(ANSI16_KEYS) {
        let plain = key.strip_prefix("bright_").unwrap_or(key);
        if let Some(colour) = named(key).or_else(|| named(plain)) {
            *slot = colour;
        }
    }
    Some(Theme {
        id: "opencode",
        name: "OpenCode",
        dark,
        ansi,
        foreground,
        background,
        cursor: foreground,
        accent: named("accent").unwrap_or(ansi[4]),
        selection: named("selection").filter(|fill| *fill != background),
        bold: None,
        selection_fg: None,
        cursor_text: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const BOTH: &str = r##"{
        "$schema": "https://opencode.ai/theme.json",
        "defs": { "ink": "#e0e0e0", "night": "#101010" },
        "theme": {
            "primary": { "dark": "#ffc799", "light": "#b36b00" },
            "error": "#ff8080",
            "success": "#99ffe4",
            "warning": "#ffc799",
            "info": "#80b0ff",
            "secondary": "#c080ff",
            "accent": "#80e0e0",
            "text": { "dark": "ink", "light": "#101010" },
            "background": { "dark": "night", "light": "#ffffff" },
            "backgroundElement": { "dark": "#232323", "light": "#eeeeee" }
        }
    }"##;

    #[test]
    fn a_file_with_both_modes_is_a_dark_and_a_light_theme() {
        let themes = parse(BOTH);
        let [(dark_suffix, dark), (light_suffix, light)] = &themes[..] else {
            panic!("two themes: {themes:?}");
        };
        assert_eq!((*dark_suffix, *light_suffix), ("", "-light"));
        assert!(dark.dark && !light.dark);
        assert_eq!((dark.background, dark.foreground), (0x10_1010, 0xe0_e0e0));
        assert_eq!((dark.accent, light.accent), (0xff_c799, 0xb3_6b00));
        assert_eq!(dark.selection, Some(0x23_2323));
        assert_eq!(dark.ansi[1], 0xff_8080, "error is red");
        assert_eq!(dark.ansi[9], 0xff_8080, "a bright slot takes the plain");
        assert_eq!(light.background, 0xff_ffff);
    }

    #[test]
    fn anything_else_is_no_theme() {
        assert!(parse("background = #101010").is_empty());
        assert!(parse(r#"{"name": "not a theme"}"#).is_empty());
    }
}
