//! Settings' plain switches: each flips one saved choice, unless
//! `config.toml` sets it.

use super::super::Desk;

impl Desk {
    pub fn toggle_notifications(&mut self) {
        if self.file_managed(self.file.notifications.is_some()) {
            return;
        }
        self.settings.notifications = !self.settings.notifications;
        let _ = self
            .prefs
            .set("notifications", &self.settings.notifications);
    }

    pub fn toggle_option_as_meta(&mut self) {
        if self.file_managed(self.file.option_as_meta.is_some()) {
            return;
        }
        self.settings.option_as_meta = !self.settings.option_as_meta;
        let _ = self
            .prefs
            .set("option_as_meta", &self.settings.option_as_meta);
    }

    pub fn toggle_copy_on_select(&mut self) {
        if self.file_managed(self.file.copy_on_select.is_some()) {
            return;
        }
        self.settings.copy_on_select = !self.settings.copy_on_select;
        let _ = self
            .prefs
            .set("copy_on_select", &self.settings.copy_on_select);
    }

    pub fn toggle_wheel_arrows(&mut self) {
        if self.file_managed(self.file.wheel_arrows.is_some()) {
            return;
        }
        self.settings.wheel_arrows = !self.settings.wheel_arrows;
        let _ = self.prefs.set("wheel_arrows", &self.settings.wheel_arrows);
    }

    pub fn toggle_confirm_close(&mut self) {
        if self.file_managed(self.file.confirm_close.is_some()) {
            return;
        }
        self.settings.confirm_close = !self.settings.confirm_close;
        let _ = self
            .prefs
            .set("confirm_close", &self.settings.confirm_close);
    }

    pub fn toggle_system_accent(&mut self) {
        if self.file_managed(self.file.system_accent.is_some()) {
            return;
        }
        self.settings.system_accent = !self.settings.system_accent;
        let _ = self
            .prefs
            .set("system_accent", &self.settings.system_accent);
    }
}
