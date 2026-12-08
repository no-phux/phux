//! How the chrome and the terminal's text are drawn: Settings' Glass,
//! Density, Animation and Font features rows.

use phux_config_core::rune::MotionStyle;
use phux_config_core::views::Density;

use crate::desk::{Desk, NoticeKind};
use crate::grid;

impl Desk {
    /// Glass behind the chrome, 0 (solid) to 100 percent, applied live.
    pub fn set_glass(&mut self, percent: u8) {
        if self.file_managed(self.file.glass.is_some()) {
            return;
        }
        self.settings.glass = percent.min(100);
        let _ = self.prefs.set("glass", &self.settings.glass);
    }

    /// The glass fraction to draw: macOS only, where the window is
    /// transparent and the system draws Liquid Glass behind it.
    pub fn glass(&self) -> f32 {
        if cfg!(target_os = "macos") {
            f32::from(self.settings.glass) / 100.0
        } else {
            0.0
        }
    }

    /// Comfortable or compact, as Settings' Density row steps. While the
    /// sidebar's view is compact the window stays so, and the row says
    /// why instead of changing what doesn't show.
    pub fn next_density(&mut self) {
        if self.view_sets_compact() {
            let view = self.views.spec.title_or(&self.views.name);
            return self.say(
                NoticeKind::Info,
                format!("The {view} sidebar view is compact. Pick another view to change it."),
            );
        }
        self.settings.density = match self.settings.density {
            Density::Comfortable => Density::Compact,
            Density::Compact => Density::Comfortable,
        };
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

    /// The next of `grid::FONT_FEATURES`, as Settings' Font features row
    /// steps. The grid's rows reshape with it; the cells keep their size.
    pub fn next_font_features(&mut self) {
        let all = grid::FONT_FEATURES;
        let at = all
            .iter()
            .position(|(_, f)| *f == self.settings.font_features);
        let next = at.map_or(0, |i| (i + 1) % all.len());
        self.settings.font_features = all[next].1;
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
        desk.next_density();
        assert_eq!(desk.density_label(), "Compact");
        desk.next_density();

        desk.views.spec.density = Density::Compact;
        assert_eq!(desk.density(), Density::Compact);
        assert_eq!(desk.density_label(), "Compact (sidebar view)");
        desk.next_density();
        assert_eq!(desk.settings.density, Density::Comfortable, "unchanged");
        let notice = desk.notice.clone().expect("the press says why");
        assert_eq!(notice.kind, NoticeKind::Info);
        assert!(
            notice.text.contains("sidebar view is compact"),
            "{notice:?}"
        );
    }
}
