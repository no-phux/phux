//! iTerm2 colour presets (`.itermcolors`): an XML property list of colours
//! by name, each as red, green and blue components from 0 to 1 in a named
//! colour space. They are read into Ghostty's own lines, so one parser
//! decides the theme (`ghostty::parse`). The format is fixed and flat, so
//! a small reader of its tags does, with no XML library.

use super::Theme;

/// iTerm's names for the colours Ghostty's keys hold.
const KEYS: [(&str, &str); 7] = [
    ("Background Color", "background"),
    ("Foreground Color", "foreground"),
    ("Cursor Color", "cursor-color"),
    ("Cursor Text Color", "cursor-text"),
    ("Selection Color", "selection-background"),
    ("Selected Text Color", "selection-foreground"),
    ("Bold Color", "bold-color"),
];

/// The preset in `text` as a theme; `None` unless it names a background
/// and foreground.
pub(super) fn parse(text: &str) -> Option<Theme> {
    let colours = dicts(text);
    let find = |name: &str| {
        colours
            .iter()
            .find(|(key, _)| *key == name)
            .and_then(|(_, body)| hex(body))
    };
    let mut lines = Vec::new();
    for (name, key) in KEYS {
        if let Some(hex) = find(name) {
            lines.push(format!("{key} = {hex}"));
        }
    }
    for slot in 0..16 {
        if let Some(hex) = find(&format!("Ansi {slot} Color")) {
            lines.push(format!("palette = {slot}={hex}"));
        }
    }
    super::ghostty::parse(&lines.join("\n"))
}

/// The text between `open` and `close` after the start of `text`, and
/// what follows it.
fn between<'a>(text: &'a str, open: &str, close: &str) -> Option<(&'a str, &'a str)> {
    let start = text.find(open)? + open.len();
    let len = text[start..].find(close)?;
    Some((
        &text[start..start + len],
        &text[start + len + close.len()..],
    ))
}

/// Each `<key>` whose value is a `<dict>`, with the dict's body. Colour
/// dicts hold no dicts, so the first `</dict>` ends one.
fn dicts(text: &str) -> Vec<(&str, &str)> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some((key, after)) = between(rest, "<key>", "</key>") {
        rest = after;
        let value = after.trim_start();
        if value.starts_with("<dict>")
            && let Some((body, after)) = between(value, "<dict>", "</dict>")
        {
            out.push((key.trim(), body));
            rest = after;
        }
    }
    out
}

/// The value written after `<key>name</key>` in a dict's `body`.
fn value<'a>(body: &'a str, name: &str) -> Option<&'a str> {
    let mut rest = body;
    while let Some((key, after)) = between(rest, "<key>", "</key>") {
        if key.trim() == name {
            let after = after.trim_start();
            let open = after.find('>')?;
            let tag = after.get(1..open)?;
            return between(after, &format!("<{tag}>"), &format!("</{tag}>"))
                .map(|(v, _)| v.trim());
        }
        rest = after;
    }
    None
}

/// One colour as `#rrggbb`. iTerm writes sRGB, a calibrated (generic) RGB
/// near enough sRGB to read as it, or Display P3, which is brought into
/// sRGB.
fn hex(body: &str) -> Option<String> {
    let channel = |name: &str| value(body, name)?.parse::<f32>().ok();
    let rgb = [
        channel("Red Component")?,
        channel("Green Component")?,
        channel("Blue Component")?,
    ];
    let [r, g, b] = if value(body, "Color Space") == Some("P3") {
        from_p3(rgb)
    } else {
        rgb
    }
    .map(byte);
    Some(format!("#{r:02x}{g:02x}{b:02x}"))
}

/// Display P3 components as sRGB ones, clamped into its gamut.
fn from_p3(rgb: [f32; 3]) -> [f32; 3] {
    let linear = rune::Color::p3(rgb[0], rgb[1], rgb[2]);
    [linear.r, linear.g, linear.b].map(|c| {
        let c = c.clamp(0.0, 1.0);
        if c <= 0.003_130_8 {
            c * 12.92
        } else {
            1.055f32.mul_add(c.powf(1.0 / 2.4), -0.055)
        }
    })
}

/// A component from 0 to 1 as a byte.
fn byte(c: f32) -> u8 {
    crate::num::sat_u8((c.clamp(0.0, 1.0) * 255.0).round())
}

#[cfg(test)]
mod tests;
