//! The theme in your Ghostty config, read the way Ghostty reads it: the
//! `theme` file first, then the config and its `config-file` includes,
//! later lines winning. Only the colours are taken, the selection's and the
//! cursor text's among them. A slot the config leaves out comes from
//! Catppuccin, so the terminal always has sixteen. A `dark:X,light:Y` pair
//! is two themes, Ghostty and Ghostty Light.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use super::builtin::required;
use super::{Theme, color};

/// The config's colours as themes, read once per launch: none without a
/// config, or with one that names no background and foreground; two for a
/// light and dark pair.
pub(crate) fn ghostty() -> &'static [Theme] {
    static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();
    THEMES.get_or_init(read)
}

fn read() -> Vec<Theme> {
    let Some(home) = std::env::var_os("HOME").map(PathBuf::from) else {
        return Vec::new();
    };
    let config_home = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| home.join(".config"));
    read_in(&home, &config_home)
}

/// `read` for an explicit home and XDG config directory.
fn read_in(home: &Path, config_home: &Path) -> Vec<Theme> {
    let mac = home.join("Library/Application Support/com.mitchellh.ghostty");
    let main = [
        config_home.join("ghostty/config"),
        config_home.join("ghostty/config.ghostty"),
        mac.join("config"),
        mac.join("config.ghostty"),
    ]
    .into_iter()
    .find(|path| path.is_file());
    let Some((main, own)) = main.and_then(|main| super::read_config(&main).map(|own| (main, own)))
    else {
        return Vec::new();
    };
    let mut texts = vec![own];
    texts.extend(includes(&main, &texts[0], home));
    let joined = texts.join("\n");
    // The config's own lines win over either theme file's.
    let with = |file: Option<PathBuf>| {
        let themed = file.and_then(|path| super::read_config(&path));
        let all: Vec<String> = themed.into_iter().chain(texts.iter().cloned()).collect();
        parse(&all.join("\n"))
    };
    let (first, light) = theme_files(&joined, config_home);
    let light = light.and_then(|file| with(Some(file))).map(|theme| Theme {
        id: "ghostty-light",
        name: "Ghostty Light",
        ..theme
    });
    with(first).into_iter().chain(light).collect()
}

/// `key = value` lines, comments and blanks skipped, values unquoted.
pub(super) fn lines(text: &str) -> impl Iterator<Item = (&str, &str)> {
    text.lines().filter_map(|line| {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            return None;
        }
        let (key, value) = line.split_once('=')?;
        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|v| v.strip_suffix('"'))
            .unwrap_or(value);
        Some((key.trim(), value))
    })
}

/// `#rrggbb`, `rrggbb` or `#rgb`.
pub(super) fn hex(value: &str) -> Option<u32> {
    let body = value.trim().trim_start_matches('#');
    let digits = |s: &str| s.bytes().all(|b| b.is_ascii_hexdigit());
    match body.len() {
        6 if digits(body) => u32::from_str_radix(body, 16).ok(),
        3 if digits(body) => {
            let wide: String = body.chars().flat_map(|c| [c, c]).collect();
            u32::from_str_radix(&wide, 16).ok()
        }
        _ => None,
    }
}

/// The colours in `text` as a theme. Later lines win; a line that isn't a
/// colour leaves the earlier one standing.
pub(super) fn parse(text: &str) -> Option<Theme> {
    let mut named = [None; NAMED.len()];
    let mut palette = [None; 16];
    for (key, value) in lines(text) {
        if key == "palette" {
            set_palette(&mut palette, value);
        } else if let Some(at) = NAMED.iter().position(|name| *name == key) {
            named[at] = hex(value).or(named[at]);
        }
    }
    let [
        background,
        foreground,
        cursor,
        cursor_text,
        bold,
        selection,
        selection_fg,
    ] = named;
    let (background, foreground) = (background?, foreground?);
    let dark = color(background).luminance() < 0.4;
    let mut ansi = required(if dark {
        "catppuccin-mocha"
    } else {
        "catppuccin-latte"
    })
    .ansi;
    for (slot, found) in ansi.iter_mut().zip(palette) {
        if let Some(colour) = found {
            *slot = colour;
        }
    }
    Some(Theme {
        id: "ghostty",
        name: "Ghostty",
        dark,
        ansi,
        foreground,
        background,
        cursor: cursor.unwrap_or(foreground),
        // The blue slot: a cursor is often the foreground, which no wash reads on.
        accent: ansi[4],
        selection,
        bold,
        selection_fg,
        cursor_text,
    })
}

/// The keys `parse` reads one colour from, in the order it unpacks them.
const NAMED: [&str; 7] = [
    "background",
    "foreground",
    "cursor-color",
    "cursor-text",
    "bold-color",
    "selection-background",
    "selection-foreground",
];

/// A `palette = N=#rrggbb` line's colour into slot `N`; anything else
/// leaves the palette as it was.
fn set_palette(palette: &mut [Option<u32>; 16], value: &str) {
    if let Some((slot, colour)) = value.split_once('=')
        && let Ok(slot) = slot.trim().parse::<usize>()
        && let Some(found) = palette.get_mut(slot)
        && let Some(colour) = hex(colour)
    {
        *found = Some(colour);
    }
}

/// The texts of `config-file` includes, in order. Ghostty marks an optional
/// include with `?` outside the quotes.
fn includes(main: &Path, text: &str, home: &Path) -> Vec<String> {
    lines(text)
        .filter(|(key, _)| *key == "config-file")
        .filter_map(|(_, value)| {
            let value = value.trim_start_matches('?').trim().trim_matches('"');
            if value.is_empty() {
                return None;
            }
            let path = if Path::new(value).is_absolute() {
                PathBuf::from(value)
            } else if let Some(rest) = value.strip_prefix("~/") {
                home.join(rest)
            } else {
                main.parent().unwrap_or_else(|| Path::new(".")).join(value)
            };
            super::read_config(&path)
        })
        .collect()
}

/// The files the last `theme` line names: the one theme, or the dark and
/// light of a `dark:X,light:Y` pair, by path or from the user's and
/// Ghostty's own theme folders.
fn theme_files(text: &str, config_home: &Path) -> (Option<PathBuf>, Option<PathBuf>) {
    let Some((_, value)) = lines(text).filter(|(key, _)| *key == "theme").last() else {
        return (None, None);
    };
    if !value.contains(':') {
        return (theme_file(value, config_home), None);
    }
    let half = |mode: &str| {
        let name = value
            .split(',')
            .find_map(|part| part.trim().strip_prefix(mode))?;
        theme_file(name, config_home)
    };
    (half("dark:"), half("light:"))
}

/// The theme file `name` names, by path or in a theme folder.
fn theme_file(name: &str, config_home: &Path) -> Option<PathBuf> {
    let name = name.trim();
    if name.is_empty() {
        return None;
    }
    if Path::new(name).is_absolute() {
        return Some(PathBuf::from(name));
    }
    [
        config_home.join("ghostty/themes").join(name),
        Path::new("/Applications/Ghostty.app/Contents/Resources/ghostty/themes").join(name),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r##"
# a comment
background = #1a1b26
foreground = "#c0caf5"
cursor-color = fff
bold-color = #ff9e64
palette = 1=#f7768e
palette = 4=#7aa2f7
palette = 99=#000000
font-size = 14
"##;

    #[test]
    fn colours_come_through_and_the_rest_is_catppuccin() {
        let theme = parse(CONFIG).expect("a theme");
        assert_eq!(theme.background, 0x001a_1b26);
        assert_eq!(theme.foreground, 0x00c0_caf5);
        assert_eq!(theme.cursor, 0x00ff_ffff);
        assert_eq!(theme.ansi[1], 0x00f7_768e);
        assert_eq!(theme.ansi[2], required("catppuccin-mocha").ansi[2]);
        assert_eq!(theme.accent, 0x007a_a2f7);
        assert_eq!(theme.bold, Some(0x00ff_9e64));
        assert!(theme.dark);
        assert_eq!(theme.id, "ghostty");
    }

    #[test]
    fn a_light_background_reads_as_light_and_needs_both_colours() {
        let light = parse("background = #fdf6e3\nforeground = #586e75").expect("a theme");
        assert!(!light.dark);
        assert_eq!(light.ansi, required("catppuccin-latte").ansi);
        assert_eq!(light.cursor, light.foreground);
        assert_eq!(parse("background = #000000"), None);
        assert_eq!(parse("background = #000000\nforeground = blue"), None);
    }

    #[test]
    fn later_lines_win_and_a_bad_one_keeps_the_earlier() {
        let theme =
            parse("background=#000\nforeground=#fff\nbackground = #123456\nbackground = nope")
                .expect("a theme");
        assert_eq!(theme.background, 0x0012_3456);
    }

    #[test]
    fn the_theme_file_is_read_first_and_includes_after() {
        let dir = std::env::temp_dir().join(format!("phux-rune-ghostty-{}", std::process::id()));
        let config_home = dir.join("config");
        std::fs::create_dir_all(config_home.join("ghostty/themes")).unwrap();
        std::fs::write(
            config_home.join("ghostty/themes/Mine"),
            "background = #111111\nforeground = #eeeeee\npalette = 4=#123456",
        )
        .unwrap();
        std::fs::write(config_home.join("ghostty/extra"), "foreground = #dddddd").unwrap();
        std::fs::write(
            config_home.join("ghostty/config"),
            "theme = dark:Mine,light:Other\nconfig-file = ?\"extra\"\nbackground = #222222",
        )
        .unwrap();
        std::fs::write(
            config_home.join("ghostty/themes/Other"),
            "background = #fdf6e3\nforeground = #586e75\npalette = 4=#268bd2",
        )
        .unwrap();
        let themes = read_in(&dir, &config_home);
        std::fs::remove_dir_all(&dir).unwrap();
        let [theme, light] = themes.as_slice() else {
            panic!("a dark and a light theme: {themes:?}");
        };
        assert_eq!(theme.background, 0x0022_2222);
        assert_eq!(theme.foreground, 0x00dd_dddd);
        assert_eq!(theme.accent, 0x0012_3456);
        assert_eq!((theme.id, light.id), ("ghostty", "ghostty-light"));
        assert_eq!(light.accent, 0x0026_8bd2, "the light half's own palette");
        assert_eq!(
            light.background, 0x0022_2222,
            "the config's lines still win"
        );
    }

    #[test]
    fn selection_and_cursor_text_come_through() {
        let theme = parse(
            "background = #000\nforeground = #fff\nselection-background = #33467c\n\
             selection-foreground = #c0caf5\ncursor-text = #1a1b26",
        )
        .expect("a theme");
        assert_eq!(theme.selection, Some(0x0033_467c));
        assert_eq!(theme.selection_fg, Some(0x00c0_caf5));
        assert_eq!(theme.cursor_text, Some(0x001a_1b26));
    }

    #[test]
    fn no_config_is_no_theme() {
        let dir = std::env::temp_dir().join("phux-rune-ghostty-none");
        assert!(read_in(&dir, &dir).is_empty());
    }
}
