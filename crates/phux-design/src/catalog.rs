//! The unified theme catalog, in one id namespace: `tokens/src/themes.json`
//! and the house terminal, generated into [`tokens::CATALOG`].

use std::sync::OnceLock;

use crate::color::Rgb8;
use crate::solve::Theme;
use crate::tokens;

/// One theme: a terminal palette, the chrome accent, which clients ship it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogTheme {
    pub id: &'static str,
    pub name: &'static str,
    pub bg: Rgb8,
    pub fg: Rgb8,
    pub cursor: Rgb8,
    pub accent: Option<Rgb8>,
    /// Optional chrome overrides for positive status and subdued text.
    pub good: Option<Rgb8>,
    pub quiet: Option<Rgb8>,
    pub selection_bg: Option<Rgb8>,
    pub dark: bool,
    pub ansi: [Rgb8; 16],
    /// `rune`, `mobile`, `tui`.
    pub ships: &'static [&'static str],
    /// Whether it has an alternate app icon.
    pub icon: bool,
}

impl CatalogTheme {
    /// The solver's input.
    #[must_use]
    pub const fn input(&self) -> Theme {
        Theme {
            bg: self.bg,
            fg: self.fg,
            ansi: self.ansi,
            cursor: Some(self.cursor),
            accent: self.accent,
            selection_bg: self.selection_bg,
            dark: Some(self.dark),
        }
    }

    #[must_use]
    pub fn ships_in(&self, client: &str) -> bool {
        self.ships.contains(&client)
    }
}

/// The catalog and the ids older clients stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Catalog {
    pub themes: Vec<CatalogTheme>,
    /// Old id → catalog id, for stored preferences.
    pub aliases: Vec<(&'static str, &'static str)>,
    /// Mobile's own older ids.
    pub legacy_mobile: Vec<(&'static str, &'static str)>,
}

impl Catalog {
    /// The theme `id` names, through an alias if it is an old id.
    #[must_use]
    pub fn find(&self, id: &str) -> Option<&CatalogTheme> {
        let id = self
            .aliases
            .iter()
            .find(|(old, _)| *old == id)
            .map_or(id, |(_, new)| *new);
        self.themes.iter().find(|t| t.id == id)
    }

    /// The themes `client` ships, in catalog order.
    pub fn shipped<'a>(&'a self, client: &'a str) -> impl Iterator<Item = &'a CatalogTheme> + 'a {
        self.themes.iter().filter(move |t| t.ships_in(client))
    }
}

/// The generated catalog.
#[must_use]
pub fn catalog() -> &'static Catalog {
    static CATALOG: OnceLock<Catalog> = OnceLock::new();
    CATALOG.get_or_init(|| Catalog {
        themes: tokens::CATALOG.to_vec(),
        aliases: tokens::CATALOG_ALIASES.to_vec(),
        legacy_mobile: tokens::CATALOG_LEGACY_MOBILE.to_vec(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_has_unique_ids_and_follows_aliases() {
        let c = catalog();
        for (i, t) in c.themes.iter().enumerate() {
            assert!(c.themes[i + 1..].iter().all(|o| o.id != t.id), "{}", t.id);
        }
        assert_eq!(c.themes[0].id, "phux", "the house terminal is first");
        assert_eq!(c.find("midnight").map(|t| t.id), Some("phux"));
        assert_eq!(c.find("catppuccin").map(|t| t.id), Some("catppuccin-mocha"));
        assert!(c.find("gone").is_none());
        assert!(c.shipped("rune").all(|t| t.ships_in("rune")));
        assert!(c.legacy_mobile.contains(&("gruvbox", "gruvbox-material")));
    }
}
