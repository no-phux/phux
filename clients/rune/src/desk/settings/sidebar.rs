//! The sidebar beside the panes: whether it shows, docks or peeks, how
//! wide it is, and where that leaves the tabs.

use phux_config_core::rune::{TabBar, TitleBar};

use crate::desk::Desk;

/// The least room a usable terminal needs beside the docked sidebar.
pub(super) const MIN_STAGE: f32 = 420.0;

impl Desk {
    pub(crate) const fn has_desktop_toolbar(&self) -> bool {
        self.phone.is_none() && !self.bare_chromeless() && self.quick.is_none()
    }

    pub(crate) fn compact_toolbar(&self) -> bool {
        self.window_w > 0.0 && self.window_w < MIN_STAGE
    }

    /// With the sidebar folded, on a desktop window, the tabs carry the
    /// layout: the strip stays at the top from the first tab, with the new
    /// tab button and, at its head, the menu that switches sessions. A peek
    /// over the panes leaves them so.
    pub(crate) fn tabs_folded(&self) -> bool {
        self.has_desktop_toolbar() && !self.sidebar_docked()
    }

    /// Classic tabs was a switch of its own; it is the folded sidebar now.
    /// A saved one folds the sidebar once, and is forgotten.
    pub(in crate::desk) fn forget_classic_tabs(&mut self) {
        if !self.prefs.contains("classic_tabs") {
            return;
        }
        if self.prefs.get("classic_tabs") == Some(true) {
            self.set_sidebar_open(false);
        }
        let _ = self.prefs.remove("classic_tabs");
    }

    /// The title bar as it shows now: one that waits for the pointer stays
    /// out while a folded sidebar leaves the tabs in it, unless Settings
    /// turned that off.
    pub(crate) fn title_bar(&self) -> TitleBar {
        let tabs_up =
            self.settings.chrome.folded_tabs && self.tabs_folded() && self.tab_bar() == TabBar::Top;
        match self.settings.title_bar {
            TitleBar::Hover if tabs_up => TitleBar::Shown,
            bar => bar,
        }
    }

    pub fn toggle_sidebar(&mut self) {
        // A narrow window folds the sidebar on its own; the toggle peeks
        // without overwriting the preference a wider window restores.
        if self.sidebar_narrow() {
            self.sidebar_peek = !self.sidebar_peek;
            return;
        }
        self.set_sidebar_open(!self.sidebar_docked());
    }

    /// The saved preference, which a wide enough window shows.
    pub fn set_sidebar_open(&mut self, open: bool) {
        if open != self.sidebar_open {
            self.views.moved = self.clock;
        }
        // A docked sidebar is no peek, and folding one leaves none behind;
        // the folded strip's session menu goes with the fold.
        self.sidebar_peek = false;
        self.pointer.session_menu = false;
        self.sidebar_open = open;
        let _ = self.prefs.set("sidebar_open", &self.sidebar_open);
    }

    /// Whether the sidebar docked or left a moment ago: the panes then
    /// move on its drawer spring, not their own quicker one, so the fold
    /// carries the drawer, the gutters and the panes as one.
    pub fn sidebar_moving(&self) -> bool {
        self.clock - self.views.moved < 0.5
    }

    /// Whether the window is too narrow for the sidebar beside a usable
    /// terminal. Unknown (before the first layout) counts as wide.
    pub fn sidebar_narrow(&self) -> bool {
        self.window_w > 0.0 && self.window_w < self.sidebar_width() + MIN_STAGE
    }

    /// Where the tabs go now: `auto` resolves to the title bar while the
    /// sidebar is not docked beside the panes, and to nowhere else while it
    /// is, since its rows are the tabs then. A peeking sidebar covers the
    /// panes for a moment and moves nothing.
    pub fn tab_bar(&self) -> TabBar {
        match self.settings.tab_bar {
            TabBar::Auto if self.sidebar_docked() => TabBar::Hidden,
            TabBar::Auto => TabBar::Top,
            at => at,
        }
    }

    pub(crate) const fn sidebar_preferred(&self) -> bool {
        self.sidebar_open
    }

    /// The wide rail consumes layout space; a narrow peek floats over it.
    pub(crate) fn sidebar_docked(&self) -> bool {
        self.sidebar_preferred() && !self.sidebar_narrow()
    }

    pub fn sidebar_shown(&self) -> bool {
        self.sidebar_docked() || self.sidebar_peek
    }

    /// Whether the sidebar is out over the panes instead of beside them:
    /// a narrow window's, or a folded one the pointer or the toggle
    /// brought out for a moment.
    pub(crate) fn sidebar_floats(&self) -> bool {
        self.sidebar_peek && !self.sidebar_docked()
    }

    /// The sidebar's width: where its held edge has it, else the setting
    /// or the window's share.
    pub(crate) fn sidebar_width(&self) -> f32 {
        if let Some([_, live]) = self.views.edge {
            return live;
        }
        crate::ui::tokens::layout::sidebar_width(self.window_w, self.settings.sidebar_width)
    }

    /// The window's height in points, from the root's last layout; 0 until
    /// then.
    pub(crate) const fn window_height(&self) -> f32 {
        self.window_h
    }

    pub(crate) fn sidebar_compact(&self) -> bool {
        self.window_h > 0.0 && self.window_h <= phux_design::tokens::LAYOUT.breakpoint.desktop_min_h
    }

    /// With the sidebar away, one pane or the stage waiting for it is an
    /// edge-to-edge surface, with the window controls on the same ground.
    pub fn flush(&self) -> bool {
        self.phone.is_none()
            && !self.sidebar_docked()
            && matches!(
                self.connection.layout,
                None | Some(phux_client_core::layout::LayoutNode::Leaf(_))
            )
    }

    /// The root's layout: learn the window's size, and post a frame when it
    /// crosses the narrow line or starts the size glance, since `on_layout`
    /// runs after poll.
    pub fn window_laid_out(&mut self, [width, height]: [f32; 2]) {
        let was = self.sidebar_narrow();
        let previous_sidebar = self.sidebar_width();
        let was_compact = self.sidebar_compact();
        #[expect(
            clippy::float_cmp,
            reason = "any change in the reported size is a resize"
        )]
        let resized = self.window_w > 0.0 && [width, height] != [self.window_w, self.window_h];
        self.window_w = width;
        self.window_h = height;
        let crossed = was != self.sidebar_narrow();
        if crossed {
            self.sidebar_peek = false;
        }
        if resized {
            self.glance_resize();
            self.resize_live();
        }
        let sidebar_changed = (self.sidebar_width() - previous_sidebar).abs() > f32::EPSILON;
        if (crossed || resized || sidebar_changed || self.sidebar_compact() != was_compact)
            && let Some(waker) = &self.waker
        {
            waker();
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_panes_ride_the_drawer_only_while_the_sidebar_moves() {
        let mut desk = crate::test_support::window();
        desk.clock = 10.0;
        assert!(
            !desk.sidebar_moving(),
            "a focus or a split moves on its own"
        );
        desk.set_sidebar_open(!desk.sidebar_open);
        assert!(desk.sidebar_moving(), "the fold carries the panes");
        desk.clock = 10.6;
        assert!(!desk.sidebar_moving(), "and lets them go once it lands");
        desk.set_sidebar_open(desk.sidebar_open);
        assert!(
            !desk.sidebar_moving(),
            "asking for what is so moves nothing"
        );
    }

    #[test]
    fn a_saved_classic_tabs_folds_the_sidebar_once_and_is_forgotten() {
        let mut saved = rune::prefs::Prefs::memory();
        assert!(saved.set("classic_tabs", &true).is_ok());
        assert!(saved.set("sidebar_open", &true).is_ok());
        let resolved = crate::launch::Resolved::offline("test window");
        let desk = crate::desk::Desk::with_preferences(&resolved, None, saved);
        assert!(!desk.sidebar_open);
        assert!(desk.tabs_folded());
        assert_eq!(desk.prefs.get::<bool>("sidebar_open"), Some(false));
        assert!(!desk.prefs.contains("classic_tabs"));
    }
}
