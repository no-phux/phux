//! Small, installation-local choices for the keyboard and session chrome.

#[cfg(test)]
mod tests;
use super::Desk;
use super::switches::switch;

impl Desk {
    switch!(toggle_square_phone_corners, square_phone_corners);
    switch!(toggle_pin_arrows, pin_arrows);
    switch!(toggle_accessory_symbols, accessory_symbols);
    switch!(toggle_accessory_navigation, accessory_navigation);
    switch!(toggle_session_actions, session_actions);
    switch!(toggle_session_indicators, session_indicators);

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
}
