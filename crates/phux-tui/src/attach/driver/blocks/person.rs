//! What the person's own config says, as far as it is followed here.

use super::commands::Help;
use super::keys::Keys;
use super::says::Says;
use crate::attach::server_frame::new_tab_after_current;
use crate::render::Theme;
use crate::render::chrome::status_bar::StatusBarPainter;
use crate::settings::{TuiSettings, config_error_line};

/// What an attach follows of the config. It is read once.
pub(super) struct Person {
    pub(super) keys: Keys,
    /// What of them is shown when the person asks.
    pub(super) help: Help,
    /// Whether the pointer is asked for at all.
    pub(super) pointer: bool,
    /// Whether a new tab goes right after the one on screen.
    pub(super) tab_goes_next: bool,
    /// The bar, unless there is to be none.
    pub(super) bar: Option<StatusBarPainter>,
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
        // The bar says so itself, if it can.
        let told = settings
            .status_bar
            .as_ref()
            .is_some_and(StatusBarPainter::is_error_line);
        let trouble = settings.health.rejected.as_ref().filter(|_| !told);
        let trouble = trouble.map(config_error_line);
        Self {
            keys: Keys::new(settings.resolver, &settings.keybindings),
            help: Help::new(settings.keybindings, settings.which_key),
            pointer: settings.mouse_capture,
            tab_goes_next: new_tab_after_current(),
            theme: settings.theme,
            says,
            bar: settings.status_bar,
            trouble,
        }
    }
}
