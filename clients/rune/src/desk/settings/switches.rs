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
    switch!(toggle_option_as_meta, option_as_meta, file);
    switch!(toggle_copy_on_select, copy_on_select, file);
    switch!(toggle_confirm_close, confirm_close, file);
    switch!(toggle_system_accent, system_accent, file);
}
