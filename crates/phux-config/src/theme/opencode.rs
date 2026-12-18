//! An `OpenCode` theme file as `colors.toml` text, one per mode it draws.
//!
//! `OpenCode` has two theme files and both read here. The terminal one
//! (`https://opencode.ai/theme.json`) has a `theme` table of named slots
//! (`primary`, `text`, `background`, ...) whose values are a colour, the
//! name of a `defs` entry or of another slot, or a `{dark, light}` pair.
//! The desktop one (`https://opencode.ai/desktop-theme.json`) has a `light`
//! and a `dark` variant, each a `palette` or `seeds` of a few colours.
//!
//! Only the colours phux's theme cascade reads are taken: nothing here
//! decides how a theme resolves, and syntax or diff slots have no place in
//! a terminal multiplexer's chrome.

use std::fmt::Write as _;

use serde_json::{Map, Value};

use super::{BLACK, Rgb, ThemeMode, WHITE};

/// The most a reference may hop through `defs` and other slots.
const MAX_HOPS: usize = 8;

/// How far ink is mixed toward the ground for muted text, as `OpenCode`
/// Desktop derives it.
const MUTED: f64 = 0.35;

/// `text` as `colors.toml`, for each mode the file draws: dark first. A
/// file whose two modes come out the same is one theme.
///
/// # Errors
///
/// Why `text` is not an `OpenCode` theme.
pub fn colors_toml(text: &str) -> Result<Vec<(ThemeMode, String)>, String> {
    let doc: Value = serde_json::from_str(text).map_err(|err| format!("not JSON: {err}"))?;
    let doc = doc
        .as_object()
        .ok_or("not an OpenCode theme: not a table")?;
    let mut out: Vec<(ThemeMode, String)> = Vec::new();
    for mode in [ThemeMode::Dark, ThemeMode::Light] {
        let Some(colors) = variant(doc, mode) else {
            continue;
        };
        let toml = render(mode, &colors);
        if !out.iter().any(|(_, other)| same_colors(other, &toml)) {
            out.push((mode, toml));
        }
    }
    if out.is_empty() {
        return Err(
            "not an OpenCode theme: it needs a `theme` table with `background` and `text`, \
             or a `dark` or `light` palette"
                .to_owned(),
        );
    }
    Ok(out)
}

/// Whether two rendered themes differ only in the mode they name.
fn same_colors(a: &str, b: &str) -> bool {
    let colors = |text: &str| -> Vec<String> {
        text.lines()
            .filter(|line| !line.starts_with("mode "))
            .map(str::to_owned)
            .collect()
    };
    colors(a) == colors(b)
}

type Colors = Vec<(&'static str, Rgb)>;

fn render(mode: ThemeMode, colors: &Colors) -> String {
    let mut out = format!("mode = \"{mode}\"\n");
    for (key, c) in colors {
        let _ = writeln!(out, "{key} = \"#{:02x}{:02x}{:02x}\"", c.r, c.g, c.b);
    }
    out
}

/// The cascade's keys for `mode`, or `None` when the file has no such mode
/// or it lacks a ground or an ink.
fn variant(doc: &Map<String, Value>, mode: ThemeMode) -> Option<Colors> {
    doc.get("theme")
        .and_then(Value::as_object)
        .map_or_else(|| desktop(doc, mode), |theme| terminal(doc, theme, mode))
}

/// The terminal file's slots, each beside the cascade key it fills.
const TERMINAL_SLOTS: [(&str, &str); 11] = [
    ("background", "background"),
    ("foreground", "text"),
    ("muted", "textMuted"),
    ("accent", "primary"),
    ("selection", "backgroundElement"),
    ("red", "error"),
    ("green", "success"),
    ("yellow", "warning"),
    ("blue", "info"),
    ("magenta", "secondary"),
    ("cyan", "accent"),
];

fn terminal(
    doc: &Map<String, Value>,
    theme: &Map<String, Value>,
    mode: ThemeMode,
) -> Option<Colors> {
    let defs = doc.get("defs").and_then(Value::as_object);
    let colors: Colors = TERMINAL_SLOTS
        .iter()
        .filter_map(|(key, slot)| {
            Some((*key, slot_color(theme.get(*slot)?, theme, defs, mode, 0)?))
        })
        .collect();
    complete(colors)
}

/// A slot's colour: a hex string, a `defs` or slot name, or the half of a
/// `{dark, light}` pair `mode` picks. `None` for `transparent`, an ANSI
/// index, or a name that leads nowhere: the cascade fills what is missing.
fn slot_color(
    value: &Value,
    theme: &Map<String, Value>,
    defs: Option<&Map<String, Value>>,
    mode: ThemeMode,
    hops: usize,
) -> Option<Rgb> {
    if hops > MAX_HOPS {
        return None;
    }
    match value {
        Value::String(text) => hex(text).or_else(|| {
            let next = defs.and_then(|d| d.get(text)).or_else(|| theme.get(text))?;
            slot_color(next, theme, defs, mode, hops + 1)
        }),
        Value::Object(pair) => {
            let half = match mode {
                ThemeMode::Dark => "dark",
                ThemeMode::Light => "light",
            };
            slot_color(pair.get(half)?, theme, defs, mode, hops + 1)
        }
        _ => None,
    }
}

fn desktop(doc: &Map<String, Value>, mode: ThemeMode) -> Option<Colors> {
    let half = match mode {
        ThemeMode::Dark => "dark",
        ThemeMode::Light => "light",
    };
    let variant = doc.get(half)?.as_object()?;
    let table = variant
        .get("palette")
        .or_else(|| variant.get("seeds"))?
        .as_object()?;
    let get = |key: &str| table.get(key).and_then(Value::as_str).and_then(hex);
    let ground = get("neutral")?;
    // `seeds` name no ink: `OpenCode` takes the end of the scale opposite
    // the ground.
    let ink = get("ink").unwrap_or(match mode {
        ThemeMode::Dark => WHITE,
        ThemeMode::Light => BLACK,
    });
    let mut colors: Colors = vec![
        ("background", ground),
        ("foreground", ink),
        ("muted", ink.mix(ground, MUTED)),
    ];
    for (key, from) in [
        ("accent", ["primary", "interactive"]),
        ("red", ["error", "diffDelete"]),
        ("green", ["success", "diffAdd"]),
        ("yellow", ["warning", "warning"]),
        ("blue", ["info", "interactive"]),
        ("magenta", ["accent", "primary"]),
        ("cyan", ["interactive", "info"]),
    ] {
        if let Some(c) = from.into_iter().find_map(get) {
            colors.push((key, c));
        }
    }
    complete(colors)
}

/// `colors` when it can be a theme: a ground, an ink, and the six hues the
/// cascade cannot invent.
fn complete(colors: Colors) -> Option<Colors> {
    let has = |key: &str| colors.iter().any(|(k, _)| *k == key);
    [
        "background",
        "foreground",
        "red",
        "green",
        "yellow",
        "blue",
        "magenta",
        "cyan",
    ]
    .into_iter()
    .all(has)
    .then_some(colors)
}

/// `#rgb`, `#rrggbb` or `#rrggbbaa` (alpha dropped).
fn hex(text: &str) -> Option<Rgb> {
    let digits = text.trim().strip_prefix('#')?;
    if digits.len() == 3 && digits.is_ascii() {
        let wide: String = digits.chars().flat_map(|c| [c, c]).collect();
        return Rgb::parse_hex(&format!("#{wide}"));
    }
    Rgb::parse_hex(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TERMINAL: &str = r##"{
      "$schema": "https://opencode.ai/theme.json",
      "defs": { "bg": "#101010", "fg": "#FFF", "err": "#FF8080" },
      "theme": {
        "primary": { "dark": "#FFC799", "light": "#B36B00" },
        "secondary": "#99FFE4",
        "accent": "primary",
        "error": "err",
        "warning": "#FFC799",
        "success": "#99FFE4",
        "info": "#8fb4ff",
        "text": { "dark": "fg", "light": "bg" },
        "textMuted": "#A0A0A0",
        "background": { "dark": "bg", "light": "#FFF" },
        "backgroundElement": "transparent"
      }
    }"##;

    const DESKTOP: &str = r##"{
      "$schema": "https://opencode.ai/desktop-theme.json",
      "name": "Dracula", "id": "dracula",
      "light": { "seeds": { "neutral": "#f8f8f2", "primary": "#7c6bf5", "success": "#2fbf71",
        "warning": "#f7a14d", "error": "#d9536f", "info": "#1d7fc5", "interactive": "#7c6bf5" } },
      "dark": { "palette": { "neutral": "#1d1e28", "ink": "#f8f8f2", "primary": "#bd93f9",
        "accent": "#ff79c6", "success": "#50fa7b", "warning": "#ffb86c", "error": "#ff5555",
        "info": "#8be9fd" } }
    }"##;

    type Tested = Result<(), Box<dyn std::error::Error>>;

    fn load(toml: &str) -> Result<crate::theme::ThemeColors, Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        std::fs::write(dir.path().join(crate::theme::COLORS_FILE), toml)?;
        Ok(crate::theme::load_dir(dir.path())?)
    }

    #[test]
    fn a_terminal_theme_is_one_theme_per_mode() -> Tested {
        let themes = colors_toml(TERMINAL)?;
        assert_eq!(themes.len(), 2);
        let (mode, dark) = &themes[0];
        assert_eq!(*mode, ThemeMode::Dark);
        let dark = load(dark)?;
        assert_eq!(dark.mode, ThemeMode::Dark);
        assert_eq!(
            dark.background(),
            Rgb {
                r: 16,
                g: 16,
                b: 16
            }
        );
        assert_eq!(
            dark.foreground(),
            WHITE,
            "a three-digit colour through defs"
        );
        assert_eq!(
            dark.accent(),
            Rgb {
                r: 0xff,
                g: 0xc7,
                b: 0x99
            }
        );
        assert_eq!(
            dark.get("red"),
            Some(Rgb {
                r: 0xff,
                g: 0x80,
                b: 0x80
            })
        );
        // `accent` names the `primary` slot, which is a pair.
        assert_eq!(
            dark.get("cyan"),
            Some(Rgb {
                r: 0xff,
                g: 0xc7,
                b: 0x99
            })
        );
        let light = load(&themes[1].1)?;
        assert_eq!(light.mode, ThemeMode::Light);
        assert_eq!(light.background(), WHITE);
        assert_eq!(
            light.accent(),
            Rgb {
                r: 0xb3,
                g: 0x6b,
                b: 0x00
            }
        );
        Ok(())
    }

    #[test]
    fn a_desktop_theme_reads_palettes_and_seeds() -> Tested {
        let themes = colors_toml(DESKTOP)?;
        assert_eq!(themes.len(), 2);
        let dark = load(&themes[0].1)?;
        assert_eq!(
            dark.background(),
            Rgb {
                r: 0x1d,
                g: 0x1e,
                b: 0x28
            }
        );
        assert_eq!(
            dark.get("magenta"),
            Some(Rgb {
                r: 0xff,
                g: 0x79,
                b: 0xc6
            })
        );
        // No `interactive`: cyan is the info colour.
        assert_eq!(
            dark.get("cyan"),
            Some(Rgb {
                r: 0x8b,
                g: 0xe9,
                b: 0xfd
            })
        );
        let light = load(&themes[1].1)?;
        assert_eq!(light.mode, ThemeMode::Light);
        assert_eq!(light.foreground(), BLACK, "seeds name no ink");
        assert_eq!(
            light.get("magenta"),
            Some(Rgb {
                r: 0x7c,
                g: 0x6b,
                b: 0xf5
            })
        );
        Ok(())
    }

    #[test]
    fn modes_that_draw_alike_are_one_theme() -> Tested {
        let flat = TERMINAL
            .replace(
                r##"{ "dark": "#FFC799", "light": "#B36B00" }"##,
                r##""#FFC799""##,
            )
            .replace(r#"{ "dark": "fg", "light": "bg" }"#, r#""fg""#)
            .replace(r##"{ "dark": "bg", "light": "#FFF" }"##, r#""bg""#);
        let themes = colors_toml(&flat)?;
        assert_eq!(themes.len(), 1);
        assert_eq!(themes[0].0, ThemeMode::Dark);
        Ok(())
    }

    #[test]
    fn what_is_not_a_theme_says_so() {
        assert!(
            colors_toml("background = #101010")
                .unwrap_err()
                .contains("not JSON")
        );
        assert!(colors_toml("[]").is_err());
        assert!(colors_toml(r##"{"theme": {"text": "#fff"}}"##).is_err());
        // A reference that only names itself never resolves.
        let looped = r##"{"theme": {"background": "background", "text": "#fff"}}"##;
        assert!(colors_toml(looped).is_err());
    }
}
