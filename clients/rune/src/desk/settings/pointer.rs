//! The wheel, the trackpad and the page keys over the panes: what they
//! send to a full-screen program, whether they ease through history, and
//! the trackpad's gestures.

use super::Desk;
use super::switches::switch;

impl Desk {
    switch!(toggle_wheel_arrows, wheel_arrows, file);
    switch!(toggle_smooth_scroll, smooth_scroll, file);
    switch!(toggle_trackpad_gestures, trackpad_gestures, file);
}

#[cfg(test)]
mod tests {
    #[test]
    fn smooth_scrolling_and_gestures_are_on_until_turned_off_and_remembered() {
        let mut desk = crate::test_support::window();
        assert!(desk.settings.smooth_scroll && desk.settings.trackpad_gestures);
        assert_eq!(
            desk.config_table().smooth_scroll,
            None,
            "a default stays out"
        );
        desk.toggle_smooth_scroll();
        desk.toggle_trackpad_gestures();
        assert!(!desk.settings.smooth_scroll && !desk.settings.trackpad_gestures);
        let reopened = crate::desk::settings::Settings::load(&desk.prefs);
        assert!(!reopened.smooth_scroll && !reopened.trackpad_gestures);
        let table = desk.config_table();
        assert_eq!(
            (table.smooth_scroll, table.trackpad_gestures),
            (Some(false), Some(false))
        );
        desk.file.smooth_scroll = Some(true);
        desk.toggle_smooth_scroll();
        assert!(!desk.settings.smooth_scroll, "config.toml owns it");
    }
}
