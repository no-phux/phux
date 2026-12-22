//! Plain switches use the same field name in Settings and saved preferences.

use phux_config_core::rune::OptionAsMeta;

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
    switch!(toggle_copy_on_select, copy_on_select, file);
    switch!(toggle_confirm_close, confirm_close, file);
    switch!(toggle_system_accent, system_accent, file);

    /// Toggle alerting for panes on screen; `[notifications] suppress-focused` wins.
    pub fn toggle_alert_focused(&mut self) {
        if self.file_managed(self.notifications_file.suppress_focused.is_some()) {
            return;
        }
        self.settings.alert_focused = !self.settings.alert_focused;
        let _ = self
            .prefs
            .set("alert_focused", &self.settings.alert_focused);
    }
}

impl Desk {
    /// Which Option keys send Meta; config.toml's `option-as-meta` wins.
    pub fn set_option_as_meta(&mut self, keys: OptionAsMeta) {
        if self.settings.option_as_meta == keys
            || self.file_managed(self.file.option_as_meta.is_some())
        {
            return;
        }
        self.settings.option_as_meta = keys;
        let _ = self.prefs.set("option_as_meta", &keys);
    }

    pub(crate) const fn option_as_meta_title(keys: OptionAsMeta) -> &'static str {
        match keys {
            OptionAsMeta::Off => "Off",
            OptionAsMeta::Both => "Both",
            OptionAsMeta::Left => "Left only",
            OptionAsMeta::Right => "Right only",
        }
    }
}
