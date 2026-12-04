//! The faces and OpenType features Settings offers the terminal's text.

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

/// The saved feature list as one of [`FONT_FEATURES`]: a list it doesn't
/// hold is the default.
pub(crate) fn font_features(saved: &str) -> &'static str {
    FONT_FEATURES
        .iter()
        .find(|(_, features)| *features == saved)
        .map_or("", |(_, features)| features)
}
