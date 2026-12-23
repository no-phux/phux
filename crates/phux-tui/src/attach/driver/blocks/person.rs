//! What the person's own config says, as far as it is followed here.

use super::keys::Keys;
use super::says::Says;
use crate::attach::server_frame::new_tab_after_current;
use crate::render::Theme;
use crate::settings::{TuiSettings, config_error_line};

/// What an attach follows of the config. It is read once.
pub(super) struct Person {
    pub(super) keys: Keys,
    /// Whether the pointer is asked for at all.
    pub(super) pointer: bool,
    /// Whether a new tab goes right after the one on screen.
    pub(super) tab_goes_next: bool,
    /// The colours of what the client itself draws.
    pub(super) theme: Theme,
    /// What a program may do to the person's own terminal.
    pub(super) says: Says,
    /// Why the config is not followed, if it isn't.
    pub(super) trouble: Option<String>,
}

impl Person {
    /// Read it as 1.x does. With one that can't be read the defaults hold.
    pub(super) fn read() -> Self {
        let settings = TuiSettings::load_tolerant();
        let says = Says::new(&settings);
        Self {
            keys: Keys::new(settings.resolver, &settings.keybindings),
            pointer: settings.mouse_capture,
            tab_goes_next: new_tab_after_current(),
            theme: settings.theme,
            says,
            trouble: settings.health.rejected.as_ref().map(config_error_line),
        }
    }
}
