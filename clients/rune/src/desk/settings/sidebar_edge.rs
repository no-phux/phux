//! The sidebar's trailing edge, as a Mac sidebar's: dragged, the sidebar
//! follows the pointer and keeps the width it is let go at; the arrows
//! step it; a double click hands the width back to the window (or to
//! `config.toml`'s `[rune] sidebar-width`, which is where a window starts).

use rune::Phase;

use super::sidebar::MIN_STAGE;
use crate::desk::Desk;
use crate::ui::tokens::layout::SIDEBAR_SET;

/// Where Rune's prefs remember a width the edge set.
pub(super) const PREF: &str = "sidebar_width";

/// How far one arrow press moves the edge, in points: the grid of the
/// sidebar's insets, twice.
pub(crate) const STEP: f32 = 8.0;

/// A let-go closer than this to where the edge was taken is a click.
const STILL: f32 = 0.5;

impl Desk {
    /// The widest the sidebar may be now: its own bound, and no wider than
    /// leaves a usable terminal beside it, so a drag never folds it away.
    pub(crate) fn sidebar_widest(&self) -> f32 {
        if self.window_w <= 0.0 {
            return SIDEBAR_SET.1;
        }
        (self.window_w - MIN_STAGE).clamp(SIDEBAR_SET.0, SIDEBAR_SET.1)
    }

    fn sidebar_held(&self, width: f32) -> f32 {
        width.clamp(SIDEBAR_SET.0, self.sidebar_widest())
    }

    /// One phase of a drag on the edge, `dx` points from where it took
    /// hold. The width follows at once; letting go remembers it, unless
    /// the drag was cancelled or never moved (a click, or a double click's
    /// first press, sets nothing).
    pub(crate) fn drag_sidebar_edge(&mut self, phase: Phase, dx: f32, cancelled: bool) {
        if phase == Phase::Down {
            let width = self.sidebar_width();
            self.views.edge = Some([width, width]);
            return;
        }
        let Some([from, _]) = self.views.edge else {
            return;
        };
        let to = self.sidebar_held(from + dx);
        if phase != Phase::Up {
            self.views.edge = Some([from, to]);
            return;
        }
        self.views.edge = None;
        if !cancelled && (to - from).abs() >= STILL {
            self.set_sidebar_width(Some(to));
        }
    }

    /// An arrow on the focused edge: `way` steps wider (1) or narrower (-1).
    pub(crate) fn step_sidebar_edge(&mut self, way: f32) {
        let to = self.sidebar_held(self.sidebar_width() + way * STEP);
        self.set_sidebar_width(Some(to));
    }

    /// A double click on the edge: the window's share again, or the file's
    /// width when `config.toml` sets one.
    pub(crate) fn reset_sidebar_width(&mut self) {
        self.set_sidebar_width(None);
    }

    /// Keep `width` (`None`: give it back) and remember it for the next
    /// window. The file's `sidebar-width` still wins at launch.
    fn set_sidebar_width(&mut self, width: Option<f32>) {
        let width = width.map(|w| w.clamp(SIDEBAR_SET.0, SIDEBAR_SET.1));
        self.settings.sidebar_width = width.or(self.file.sidebar_width);
        let _ = match width {
            Some(width) => self.prefs.set(PREF, &width),
            None => self.prefs.remove(PREF),
        };
        if let Some(waker) = &self.waker {
            waker();
        }
    }
}

#[cfg(test)]
mod tests {
    use rune::Phase;

    use super::{PREF, STEP};
    use crate::desk::settings::Settings;

    fn window() -> crate::desk::Desk {
        let mut desk = crate::test_support::settings_window();
        desk.window_laid_out([1200.0, 800.0]);
        desk
    }

    #[test]
    fn the_edge_follows_the_pointer_and_keeps_the_width_let_go_at() {
        let mut desk = window();
        let start = desk.sidebar_width();
        desk.drag_sidebar_edge(Phase::Down, 0.0, false);
        desk.drag_sidebar_edge(Phase::Move, 60.0, false);
        assert_eq!(
            desk.sidebar_width(),
            start + 60.0,
            "live, under the pointer"
        );
        assert_eq!(desk.settings.sidebar_width, None, "nothing kept mid-drag");
        desk.drag_sidebar_edge(Phase::Move, 9000.0, false);
        assert_eq!(desk.sidebar_width(), 480.0, "held to its range");
        desk.drag_sidebar_edge(Phase::Up, 9000.0, false);
        assert_eq!(desk.settings.sidebar_width, Some(480.0));
        assert_eq!(desk.prefs.get::<f32>(PREF), Some(480.0));
        assert_eq!(
            Settings::load(&desk.prefs).sidebar_width,
            Some(480.0),
            "the next window starts there"
        );
        desk.reset_sidebar_width();
        assert_eq!(desk.settings.sidebar_width, None, "the window's again");
        assert_eq!(desk.prefs.get::<f32>(PREF), None);
        assert_eq!(desk.sidebar_width(), start);
    }

    #[test]
    fn a_click_or_a_cancelled_drag_sets_nothing() {
        let mut desk = window();
        let start = desk.sidebar_width();
        desk.drag_sidebar_edge(Phase::Down, 0.0, false);
        desk.drag_sidebar_edge(Phase::Up, 0.0, false);
        assert_eq!(desk.settings.sidebar_width, None, "a click");
        desk.drag_sidebar_edge(Phase::Down, 0.0, false);
        desk.drag_sidebar_edge(Phase::Move, -50.0, false);
        desk.drag_sidebar_edge(Phase::Up, -50.0, true);
        assert_eq!(desk.settings.sidebar_width, None, "Escape puts it back");
        assert_eq!(desk.sidebar_width(), start);
    }

    #[test]
    fn the_edge_never_crowds_the_terminal_off_or_the_sidebar_away() {
        let mut desk = crate::test_support::settings_window();
        desk.window_laid_out([800.0, 600.0]);
        desk.drag_sidebar_edge(Phase::Down, 0.0, false);
        desk.drag_sidebar_edge(Phase::Move, 9000.0, false);
        assert_eq!(desk.sidebar_width(), 380.0, "room left for a terminal");
        assert!(!desk.sidebar_narrow(), "still docked");
        desk.drag_sidebar_edge(Phase::Move, -9000.0, false);
        assert_eq!(desk.sidebar_width(), 160.0);
    }

    #[test]
    fn arrows_step_the_edge_and_the_files_width_is_where_a_reset_goes() {
        let mut desk = window();
        let start = desk.sidebar_width();
        desk.step_sidebar_edge(1.0);
        assert_eq!(desk.settings.sidebar_width, Some(start + STEP));
        desk.step_sidebar_edge(-1.0);
        desk.step_sidebar_edge(-1.0);
        assert_eq!(desk.settings.sidebar_width, Some(start - STEP));
        desk.file.sidebar_width = Some(300.0);
        desk.reset_sidebar_width();
        assert_eq!(desk.settings.sidebar_width, Some(300.0), "the file's");
        assert_eq!(desk.prefs.get::<f32>(PREF), None);
    }
}
