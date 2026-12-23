//! The palette bridge: phux's design roles laid over OpenCode's default
//! theme under OpenCode's own token names, registered as the `phux` theme
//! the timeline paints with. Tokens it does not name keep OpenCode's.

use phux_design::{Rgba8, Roles};
use serde_json::{Map, Value};

use crate::ui::tokens::Tokens;

/// The theme id session-view paints the timeline with.
pub(super) const THEME: &str = "phux";

/// OpenCode's token names, each with the phux role it takes.
fn pairs(r: &Roles) -> Vec<(&'static str, Rgba8)> {
    let s = &r.status;
    let ansi = |i: usize| r.syntax[i];
    vec![
        ("background-bg-base", r.layer.ground),
        ("background-bg-deep", r.layer.sidebar),
        ("background-bg-layer-01", r.layer.raised),
        ("background-bg-layer-02", r.layer.raised),
        ("background-bg-layer-03", r.layer.overlay),
        ("background-bg-layer-04", r.layer.overlay),
        // Semantic surfaces: accent buttons, the inverse/contrast control,
        // neutral dock buttons, code paths, and code blocks.
        ("background-bg-accent", r.accent.accent),
        ("background-bg-inverse", r.text.text),
        ("background-bg-contrast", r.text.text),
        ("background-bg-button-neutral", r.layer.overlay),
        ("background-bg-icon-button-contrast", r.accent.accent),
        ("background-bg-code-path", r.layer.sidebar),
        ("background-stronger", r.layer.raised),
        ("surface-raised-stronger-non-alpha", r.layer.raised),
        ("surface-raised-base-hover", r.wash.hover),
        ("text-text-base", r.text.text),
        ("text-text-muted", r.text.dim),
        ("text-text-faint", r.text.faint),
        ("text-text-inverse", r.text.inverse),
        ("text-text-contrast", r.text.inverse),
        ("text-text-accent", r.accent.accent_text),
        ("text-text-accent-hover", r.accent.accent_text),
        ("text-text-code-accent", r.accent.accent_text),
        ("text-text-code-path", r.accent.accent_text),
        ("text-base", r.text.text),
        ("text-strong", r.text.text),
        ("text-stronger", r.text.text),
        ("text-weak", r.text.dim),
        ("icon-icon-base", r.text.text),
        ("icon-icon-muted", r.text.dim),
        ("icon-icon-faint", r.text.faint),
        ("icon-icon-accent", r.accent.accent_text),
        ("icon-icon-accent-hover", r.accent.hi),
        ("icon-icon-contrast", r.text.inverse),
        ("icon-icon-inverse", r.text.inverse),
        ("icon-base", r.text.dim),
        ("icon-interactive-base", r.accent.accent_text),
        ("border-border-base", r.border.base),
        ("border-border-muted", r.border.muted),
        ("border-border-strong", r.border.strong),
        ("border-border-focus", r.border.focus),
        ("border-border-inverse", r.text.text),
        ("overlay-simple-overlay-hover", r.wash.hover),
        ("overlay-simple-overlay-pressed", r.wash.press),
        ("overlay-simple-overlay-contrast-hover", r.wash.hover),
        ("overlay-simple-overlay-contrast-pressed", r.wash.press),
        ("overlay-simple-overlay-scrim", r.layer.scrim),
        ("state-fg-success", s.done),
        ("state-fg-danger", s.failed),
        ("state-fg-warning", s.needs_you),
        ("state-fg-info", s.working),
        ("state-bg-success", s.done_wash),
        ("state-bg-danger", s.failed_wash),
        ("state-bg-warning", s.needs_you_wash),
        ("state-bg-info", s.working_wash),
        ("state-border-success", s.done_edge),
        ("state-border-danger", s.failed_edge),
        ("state-border-warning", s.needs_you_edge),
        ("state-border-info", s.working_edge),
        ("syntax-diff-add", r.diff.add_text),
        ("syntax-diff-delete", r.diff.remove_text),
        // The 16 syntax roles are the eased ANSI colours, 0-7 then bright.
        ("syntax-comment", ansi(8)),
        ("syntax-string", ansi(2)),
        ("syntax-keyword", ansi(5)),
        ("syntax-primitive", ansi(4)),
        ("syntax-property", ansi(6)),
        ("syntax-type", ansi(3)),
        ("syntax-constant", ansi(1)),
        ("syntax-punctuation", r.text.dim),
        ("syntax-variable", r.text.text),
        ("syntax-operator", ansi(6)),
        ("syntax-regexp", ansi(9)),
        ("syntax-info", ansi(12)),
    ]
}

/// `roles` as one mode's token map.
fn mode(roles: &Roles) -> Map<String, Value> {
    pairs(roles)
        .into_iter()
        .map(|(name, c)| (name.to_owned(), Value::from(c.to_hex())))
        .collect()
}

/// Register the `phux` theme from `t` when its version moved since
/// `registered`, and make it this thread's. Both modes take the window's
/// roles, so the timeline always paints in the window's own mode.
pub(super) fn apply(t: &Tokens, registered: &std::cell::Cell<Option<u64>>) {
    if registered.get() != Some(t.version) {
        let tokens = mode(&t.roles);
        session_view::themes::register(THEME, "Phux", [tokens.clone(), tokens]);
        registered.set(Some(t.version));
    }
    session_view::themes::set_active(THEME);
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_design::Mode;

    #[test]
    fn every_token_is_an_opaque_or_translucent_hex() {
        for mode_ in [Mode::Light, Mode::Dark] {
            let map = mode(&Roles::house(mode_));
            assert_eq!(
                map.len(),
                pairs(&Roles::house(mode_)).len(),
                "no name twice"
            );
            for (name, value) in &map {
                let hex = value.as_str().unwrap_or_default();
                assert!(Rgba8::parse(hex).is_some(), "{name}: {hex}");
            }
        }
    }

    #[test]
    fn semantic_controls_take_the_window_roles() {
        let roles = Roles::house(Mode::Dark);
        let map = mode(&roles);
        let token = |name: &str| map.get(name).and_then(Value::as_str);
        let accent = roles.accent.accent.to_hex();
        let inverse = roles.text.inverse.to_hex();
        assert_eq!(
            token("background-bg-icon-button-contrast"),
            Some(accent.as_str())
        );
        assert_eq!(token("text-text-contrast"), Some(inverse.as_str()));
        assert_eq!(token("background-bg-accent"), Some(accent.as_str()));
    }

    #[test]
    fn the_registered_theme_paints_the_window_ground() {
        let roles = Roles::house(Mode::Dark);
        let tokens = mode(&roles);
        session_view::themes::register(THEME, "Phux", [tokens.clone(), tokens]);
        session_view::themes::set_active(THEME);
        let ground = session_view::palette::token(true, "background-bg-base");
        let want = crate::ui::tokens::Paint::paint(roles.layer.ground);
        let got = ground.expect("the token resolves");
        assert!(
            (got.r - want.r).abs() < 0.01 && (got.g - want.g).abs() < 0.01,
            "{got:?} vs {want:?}"
        );
    }
}
