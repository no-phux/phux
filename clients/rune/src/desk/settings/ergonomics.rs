//! Small, installation-local choices for the keyboard and session chrome.

#[cfg(test)]
mod tests;
use super::Desk;

impl Desk {
    pub fn toggle_square_phone_corners(&mut self) {
        self.settings.square_phone_corners = !self.settings.square_phone_corners;
        let _ = self
            .prefs
            .set("square_phone_corners", &self.settings.square_phone_corners);
    }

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

    /// The desktop's existing native material, without a hidden onboarding step.
    pub fn next_glass(&mut self) {
        let next = match self.settings.glass {
            0 => 40,
            1..=40 => 70,
            41..=70 => 100,
            _ => 0,
        };
        self.set_glass(next);
    }

    pub fn toggle_pin_arrows(&mut self) {
        self.settings.pin_arrows = !self.settings.pin_arrows;
        let _ = self.prefs.set("pin_arrows", &self.settings.pin_arrows);
    }

    pub fn toggle_accessory_symbols(&mut self) {
        self.settings.accessory_symbols = !self.settings.accessory_symbols;
        let _ = self
            .prefs
            .set("accessory_symbols", &self.settings.accessory_symbols);
    }

    pub fn toggle_accessory_navigation(&mut self) {
        self.settings.accessory_navigation = !self.settings.accessory_navigation;
        let _ = self
            .prefs
            .set("accessory_navigation", &self.settings.accessory_navigation);
    }

    pub fn toggle_session_actions(&mut self) {
        self.settings.session_actions = !self.settings.session_actions;
        let _ = self
            .prefs
            .set("session_actions", &self.settings.session_actions);
    }

    pub fn toggle_session_indicators(&mut self) {
        self.settings.session_indicators = !self.settings.session_indicators;
        let _ = self
            .prefs
            .set("session_indicators", &self.settings.session_indicators);
    }
}
