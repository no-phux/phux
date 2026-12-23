//! Settings' Density, Animation, Font and Font features pickers.

use phux_config_core::rune::MotionStyle;
use phux_config_core::views::Density;

use crate::desk::{Desk, NoticeKind};
use crate::grid;

impl Desk {
    /// Comfortable or compact, as Settings' Density row picks. While the
    /// sidebar's view is compact the window stays so, and the row says
    /// why instead of changing what doesn't show.
    pub fn set_density(&mut self, density: Density) {
        if self.view_sets_compact() {
            let view = self.views.spec.title_or(&self.views.name);
            return self.say(
                NoticeKind::Info,
                format!("The {view} sidebar view is compact. Pick another view to change it."),
            );
        }
        self.settings.density = density;
        let _ = self.prefs.set("density", &self.settings.density);
    }

    /// The window's density: compact when Settings or the sidebar's view
    /// asks for it.
    pub fn density(&self) -> Density {
        if self.settings.density == Density::Compact || self.view_sets_compact() {
            Density::Compact
        } else {
            Density::Comfortable
        }
    }

    /// The sidebar's view (`[sidebar.views] density`) makes the window
    /// compact, whatever Settings chose.
    pub fn view_sets_compact(&self) -> bool {
        self.views.spec.density == Density::Compact
    }

    /// The Density row's value: the window's density, and when the
    /// sidebar's view sets it, that it does.
    pub fn density_label(&self) -> String {
        match self.density() {
            Density::Comfortable => "Comfortable".to_owned(),
            Density::Compact if self.view_sets_compact() => "Compact (sidebar view)".to_owned(),
            Density::Compact => "Compact".to_owned(),
        }
    }

    /// Save only the chosen style, even when skipping over a menu item.
    pub(crate) fn set_motion(&mut self, motion: MotionStyle) {
        if self.settings.motion == motion || self.file_managed(self.file.motion.is_some()) {
            return;
        }
        self.settings.motion = motion;
        let _ = self.prefs.set("motion", &self.settings.motion);
    }

    /// Whether a change lands at once: the system's Reduce Motion
    /// (`system`), or the Animation row set to Off. For a gesture that
    /// chooses between landing and animating itself; a view's springs
    /// already take this from `MotionPairs::for_style`.
    pub(crate) fn lands_still(&self, system: bool) -> bool {
        system || self.settings.motion == MotionStyle::Off
    }

    /// The Animation row's value.
    pub fn motion_label(&self) -> String {
        Self::motion_title(self.settings.motion).to_owned()
    }

    pub(crate) const fn motion_title(style: MotionStyle) -> &'static str {
        match style {
            MotionStyle::Natural => "Natural",
            MotionStyle::Snappy => "Snappy",
            MotionStyle::Off => "Off",
        }
    }

    /// The terminal's font family; empty is the system's monospace. Any
    /// installed family may be named; one that isn't shows the system's.
    pub fn set_font(&mut self, family: &str) {
        if self.file_managed(self.file.font_family.is_some()) {
            return;
        }
        family.clone_into(&mut self.settings.font_family);
        let _ = self.prefs.set("font_family", &self.settings.font_family);
        self.font.due = true;
    }

    /// One of `grid::FONT_FEATURES`, by its feature list; a list it doesn't
    /// hold is the default. The grid's rows reshape with it; the cells keep
    /// their size.
    pub fn set_font_features(&mut self, features: &str) {
        if self.file_managed(self.file.font_features.is_some()) {
            return;
        }
        self.settings.font_features = grid::font_features(features);
        let _ = self
            .prefs
            .set("font_features", &self.settings.font_features);
        self.generation += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// With the sidebar's view compact, the Density row shows the window's
    /// density and says why, and pressing it explains rather than changing
    /// a choice that wouldn't show.
    #[test]
    fn a_compact_sidebar_view_keeps_the_density_row_honest() {
        let mut desk = crate::test_support::settings_window();
        assert_eq!(desk.density_label(), "Comfortable");
        desk.set_density(Density::Compact);
        assert_eq!(desk.density_label(), "Compact");
        assert_eq!(
            desk.prefs.get::<String>("density").as_deref(),
            Some("compact")
        );
        desk.set_density(Density::Comfortable);

        desk.views.spec.density = Density::Compact;
        assert_eq!(desk.density(), Density::Compact);
        assert_eq!(desk.density_label(), "Compact (sidebar view)");
        desk.set_density(Density::Compact);
        assert_eq!(desk.settings.density, Density::Comfortable, "unchanged");
        desk.views.spec.density = Density::Comfortable;
        assert_eq!(desk.density(), Density::Comfortable);
        let notice = desk.notice.clone().expect("the press says why");
        assert_eq!(notice.kind, NoticeKind::Info);
        assert!(
            notice.text.contains("sidebar view is compact"),
            "{notice:?}"
        );
    }

    #[test]
    fn a_picked_font_and_features_are_kept() {
        let mut desk = crate::test_support::settings_window();
        desk.set_font("Menlo");
        assert_eq!(desk.settings.font_family, "Menlo");
        assert!(desk.font.due, "the grid takes the new family");
        desk.set_font_features("'zero' 1");
        assert_eq!(desk.settings.font_features, "'zero' 1");
        desk.set_font_features("not a feature");
        assert_eq!(desk.settings.font_features, "", "unreadable is the default");
    }
}
