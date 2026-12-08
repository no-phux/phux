//! The faces and OpenType features Settings offers the terminal's text.

use std::sync::Mutex;

/// The families Settings steps through: the default, the bundled face, and
/// two the platform ships. Prefs can name any other installed family.
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) const FONT_CHOICES: &[&str] =
    &["", "JetBrainsMonoNL Nerd Font Mono", "Menlo", "Courier New"];
#[cfg(not(any(target_os = "macos", target_os = "ios")))]
pub(crate) const FONT_CHOICES: &[&str] = &[
    "",
    "JetBrainsMonoNL Nerd Font Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
];

/// The font features Settings steps through: a name and the CSS-style
/// feature list the grid's text is shaped with. Ligatures are not among
/// them: Rune turns `liga`, `clig`, `calt` and `dlig` off for every
/// monospace face after the caller's features (rune-text `shape.rs`), so
/// asking for them would change nothing.
pub(crate) const FONT_FEATURES: &[(&str, &str)] = &[
    ("Default", ""),
    ("Slashed zero", "'zero' 1"),
    ("Stylistic set 1", "'ss01' 1"),
    ("Stylistic set 2", "'ss02' 1"),
];

/// Ligature features, which monospace text never takes.
const LIGATURES: [&str; 4] = ["liga", "clig", "calt", "dlig"];

/// The most distinct custom lists a run keeps (each is leaked once).
const MAX_CUSTOM: usize = 32;

/// A saved or configured feature list as the grid shapes with it: one of
/// [`FONT_FEATURES`], or a list such as `zero, 'cv02' 1, ss01 0` written
/// the way CSS spells it. A four-letter tag stands for `1`; a value runs
/// 0 to 99. Malformed entries and ligature tags are dropped.
pub(crate) fn font_features(saved: &str) -> &'static str {
    if let Some((_, preset)) = FONT_FEATURES.iter().find(|(_, f)| *f == saved) {
        return preset;
    }
    let list: Vec<String> = saved.split(',').filter_map(feature).collect();
    let list = list.join(", ");
    if let Some((_, preset)) = FONT_FEATURES.iter().find(|(_, f)| *f == list) {
        return preset;
    }
    intern(list)
}

/// One `tag [value]` entry as `'tag' value`.
fn feature(entry: &str) -> Option<String> {
    let mut words = entry.split_whitespace();
    let tag = words.next()?.trim_matches(['\'', '"']);
    let value = words.next().map_or(Some(1), |v| v.parse::<u8>().ok())?;
    let valid = tag.len() == 4 && tag.bytes().all(|b| b.is_ascii_alphanumeric());
    if !valid || value > 99 || words.next().is_some() {
        return None;
    }
    // Rune shapes monospace text without them whatever is asked.
    if LIGATURES.contains(&tag) {
        return None;
    }
    Some(format!("'{tag}' {value}"))
}

/// `list` as a string that lives for the run, leaked once per distinct
/// list; past [`MAX_CUSTOM`] of them, the face's defaults.
fn intern(list: String) -> &'static str {
    static KNOWN: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());
    if list.is_empty() {
        return "";
    }
    let mut known = KNOWN
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some(found) = known.iter().find(|k| **k == list) {
        return found;
    }
    if known.len() >= MAX_CUSTOM {
        return "";
    }
    let leaked: &'static str = Box::leak(list.into_boxed_str());
    known.push(leaked);
    leaked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_custom_list_is_normalized_and_ligatures_dropped() {
        assert_eq!(font_features("zero, 'cv02' 1, liga"), "'zero' 1, 'cv02' 1");
        assert_eq!(
            font_features("ss01"),
            "'ss01' 1",
            "a preset by another spelling"
        );
        assert!(std::ptr::eq(
            font_features("'zero' 1, 'cv02' 1"),
            font_features("zero, cv02"),
        ));
        assert_eq!(font_features("zeros, cv0, 'ss02' 100"), "");
        assert_eq!(font_features(""), "");
        assert_eq!(font_features("calt 0"), "");
    }
}
