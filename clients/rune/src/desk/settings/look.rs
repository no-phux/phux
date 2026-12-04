//! How the chrome and the terminal's text are drawn: Settings' Density
//! and Font features rows.

use phux_config_core::views::Density;

use crate::desk::Desk;
use crate::grid;

impl Desk {
    /// Comfortable or compact, as Settings' Density row steps.
    pub fn next_density(&mut self) {
        self.settings.density = match self.settings.density {
            Density::Comfortable => Density::Compact,
            Density::Compact => Density::Comfortable,
        };
        let _ = self.prefs.set("density", &self.settings.density);
    }

    /// The window's density: compact when Settings or the sidebar's view
    /// asks for it.
    pub fn density(&self) -> Density {
        if self.settings.density == Density::Compact || self.views.spec.density == Density::Compact
        {
            Density::Compact
        } else {
            Density::Comfortable
        }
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
