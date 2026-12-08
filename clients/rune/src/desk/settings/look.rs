//! How the chrome and the terminal's text are drawn: Settings' Density,
//! How the chrome and the terminal's text are drawn: Settings' Density,
//! Animation, Font and Font features rows. Each picker sets the value it
//! chose; the `next_*` steps stay for the phone's and the tests' one-press
//! cycles.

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

    /// The other density.
    pub fn next_density(&mut self) {
        let next = match self.settings.density {
            Density::Comfortable => Density::Compact,
            Density::Compact => Density::Comfortable,
        };
        self.set_density(next);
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

    /// Natural, Snappy or Off, as Settings' Animation row steps. The
    /// window's tokens follow at once, so the next spring moves the new way.
    pub fn next_motion(&mut self) {
        if self.file_managed(self.file.motion.is_some()) {
            return;
        }
        self.settings.motion = match self.settings.motion {
            MotionStyle::Natural => MotionStyle::Snappy,
            MotionStyle::Snappy => MotionStyle::Off,
            MotionStyle::Off => MotionStyle::Natural,
        };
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
        match self.settings.motion {
            MotionStyle::Natural => "Natural",
            MotionStyle::Snappy => "Snappy",
            MotionStyle::Off => "Off",
        }
        .to_owned()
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

    /// Step to the next family in `grid::FONT_CHOICES`; one from prefs
    /// that isn't listed steps to the default.
    pub fn next_font(&mut self) {
        let at = grid::FONT_CHOICES
            .iter()
            .position(|f| *f == self.settings.font_family);
        let next = at.map_or(0, |i| (i + 1) % grid::FONT_CHOICES.len());
        self.set_font(grid::FONT_CHOICES[next]);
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

    /// The next of `grid::FONT_FEATURES`.
    pub fn next_font_features(&mut self) {
        if self.file_managed(self.file.font_features.is_some()) {
            return;
        }
        let all = grid::FONT_FEATURES;
        let at = all
            .iter()
            .position(|(_, f)| *f == self.settings.font_features);
        let next = at.map_or(0, |i| (i + 1) % all.len());
        self.set_font_features(all[next].1);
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
        desk.next_density();
        assert_eq!(desk.density_label(), "Compact");
        desk.next_density();

        desk.views.spec.density = Density::Compact;
        assert_eq!(desk.density(), Density::Compact);
        assert_eq!(desk.density_label(), "Compact (sidebar view)");
        desk.set_density(Density::Compact);
        desk.views.spec.density = Density::Comfortable;
        assert_eq!(desk.settings.density, Density::Comfortable, "unchanged");
        desk.views.spec.density = Density::Compact;
        desk.next_density();
        assert_eq!(desk.settings.density, Density::Comfortable, "unchanged");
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
