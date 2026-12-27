//! Small, installation-local choices for the keyboard and session chrome.

#[cfg(test)]
mod tests;
use super::Desk;
use super::switches::switch;

#[derive(Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub(crate) enum PhoneStyle {
    #[default]
    Classic,
    Angular,
}

impl PhoneStyle {
    pub(crate) const ALL: [Self; 2] = [Self::Classic, Self::Angular];

    pub(crate) const fn id(self) -> &'static str {
        match self {
            Self::Classic => "classic",
            Self::Angular => "angular",
        }
    }

    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Classic => "Classic",
            Self::Angular => "Angular",
        }
    }

    pub(super) fn from_id(id: &str) -> Self {
        Self::ALL
            .into_iter()
            .find(|s| s.id() == id)
            .unwrap_or_default()
    }
}

impl Desk {
    pub(crate) fn choose_phone_style(&mut self, id: &str) {
        self.settings.phone_style = PhoneStyle::from_id(id);
        let _ = self
            .prefs
            .set("phone_style", &self.settings.phone_style.id());
    }

    switch!(toggle_square_phone_corners, square_phone_corners);
    switch!(toggle_pin_arrows, pin_arrows);
    switch!(toggle_accessory_symbols, accessory_symbols);
    switch!(toggle_accessory_navigation, accessory_navigation);
    switch!(toggle_session_indicators, session_indicators);

    /// Session actions stay out at rest unless chosen or on a phone: desktop
    /// reveals New pane and Close on hover, phones keep them shown. An
    /// explicit saved choice always wins over the form's default.
    pub fn session_actions(&self) -> bool {
        self.settings
            .session_actions
            .unwrap_or_else(|| self.phone.is_some())
    }

    pub fn toggle_session_actions(&mut self) {
        let on = !self.session_actions();
        self.settings.session_actions = Some(on);
        let _ = self.prefs.set("session_actions", &on);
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
}
