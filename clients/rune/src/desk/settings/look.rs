//! Settings' Density, Animation, Font and Font features pickers.

use phux_config_core::rune::MotionStyle;
use phux_config_core::views::Density;

use crate::desk::Desk;
use crate::grid;

impl Desk {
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
