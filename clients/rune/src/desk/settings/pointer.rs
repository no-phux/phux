//! The wheel, the trackpad and the page keys over the panes: what they
//! send to a full-screen program, and whether they ease through history.

use crate::desk::Desk;

impl Desk {
    pub fn toggle_wheel_arrows(&mut self) {
        if self.file_managed(self.file.wheel_arrows.is_some()) {
            return;
        }
        self.settings.wheel_arrows = !self.settings.wheel_arrows;
        let _ = self.prefs.set("wheel_arrows", &self.settings.wheel_arrows);
    }

    pub fn toggle_smooth_scroll(&mut self) {
        if self.file_managed(self.file.smooth_scroll.is_some()) {
            return;
        }
        self.settings.smooth_scroll = !self.settings.smooth_scroll;
        let _ = self
            .prefs
            .set("smooth_scroll", &self.settings.smooth_scroll);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn smooth_scrolling_is_on_until_turned_off_and_remembered() {
        let mut desk = crate::test_support::window();
        assert!(desk.settings.smooth_scroll);
        assert_eq!(
            desk.config_table().smooth_scroll,
            None,
            "a default stays out"
        );
        desk.toggle_smooth_scroll();
        assert!(!desk.settings.smooth_scroll);
        let reopened = crate::desk::settings::Settings::load(&desk.prefs);
        assert!(!reopened.smooth_scroll);
        assert_eq!(desk.config_table().smooth_scroll, Some(false));
        desk.file.smooth_scroll = Some(true);
        desk.toggle_smooth_scroll();
        assert!(!desk.settings.smooth_scroll, "config.toml owns it");
    }
}
