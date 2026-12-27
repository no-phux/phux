//! The wheel, the trackpad and the page keys over the panes: what they
//! send to a full-screen program and whether they ease through history.

use super::Desk;
use super::switches::switch;

impl Desk {
    switch!(toggle_wheel_arrows, wheel_arrows, file);
    switch!(toggle_smooth_scroll, smooth_scroll, file);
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
