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
    switch!(toggle_session_indicators, session_indicators);

    /// Session actions stay out at rest unless chosen or on a phone: desktop
    /// reveals New pane and Close on hover, phones keep them shown. An
    /// explicit saved choice always wins over the form's default.
    pub fn session_actions(&self) -> bool {
        self.settings.session_actions.unwrap_or(true)
    }

    pub fn toggle_session_actions(&mut self) {
        let on = !self.session_actions();
        self.settings.session_actions = Some(on);
        let _ = self.prefs.set("session_actions", &on);
    }
}
