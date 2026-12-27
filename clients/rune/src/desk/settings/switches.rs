//! Plain switches use the same field name in Settings and saved preferences.

use super::super::Desk;

// Pass `file` for choices config.toml can own; omit it for local-only ones.
macro_rules! switch {
    ($method:ident, $field:ident $(, $source:ident)?) => {
        pub fn $method(&mut self) {
            $(
                if self.file_managed(self.$source.$field.is_some()) {
                    return;
                }
            )?
            let value = &mut self.settings.$field;
            *value = !*value;
            let _ = self.prefs.set(stringify!($field), value);
        }
    };
}
pub(super) use switch;

impl Desk {
    switch!(toggle_notifications, notifications, file);
    switch!(toggle_confirm_close, confirm_close, file);

    /// Toggle alerting for panes on screen; `[notifications] suppress-focused` wins.
    pub fn toggle_alert_focused(&mut self) {
        if self.file_managed(self.inbox.alerts.policy.focus_from_file) {
            return;
        }
        self.settings.alert_focused = !self.settings.alert_focused;
        let _ = self
            .prefs
            .set("alert_focused", &self.settings.alert_focused);
    }
}
