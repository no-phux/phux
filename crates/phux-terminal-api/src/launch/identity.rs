//! The terminal a pane's program is told it runs in.
//!
//! A server inherits the environment of whatever started it: start it from
//! iTerm and every pane would claim `TERM_PROGRAM=iTerm.app`, carry
//! `ITERM_SESSION_ID`, and pass `LC_TERMINAL=iTerm2` on through ssh's
//! default `SendEnv LC_*`. Programs that pick escape dialects by terminal
//! name (notifications, image protocols, key encodings) then speak the
//! wrong one. Panes run in phux, so they say so.

use std::ffi::{OsStr, OsString};

/// What every pane's program reads as `TERM_PROGRAM`.
pub const TERM_PROGRAM: &str = "phux";

/// What every pane's program reads as `TERM_PROGRAM_VERSION`.
pub const TERM_PROGRAM_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Variables that name the terminal the server itself was started from.
/// None of them describes a pane, so a pane never inherits them.
pub const OUTER_TERMINAL_ENV: &[&str] = &[
    "TERM_PROGRAM",
    "TERM_PROGRAM_VERSION",
    "TERM_SESSION_ID",
    "ITERM_SESSION_ID",
    "ITERM_PROFILE",
    "LC_TERMINAL",
    "LC_TERMINAL_VERSION",
    "KITTY_WINDOW_ID",
    "KITTY_PID",
    "KITTY_PUBLIC_KEY",
    "WEZTERM_PANE",
    "WEZTERM_UNIX_SOCKET",
    "WEZTERM_EXECUTABLE",
    "GHOSTTY_RESOURCES_DIR",
    "GHOSTTY_BIN_DIR",
    "ALACRITTY_WINDOW_ID",
    "ALACRITTY_SOCKET",
    "WT_SESSION",
    "VTE_VERSION",
    "KONSOLE_DBUS_SESSION",
    "TERMINAL_EMULATOR",
];

/// Whether `key` names the server's outer terminal rather than the pane.
#[must_use]
pub fn is_outer_terminal_key(key: &OsStr) -> bool {
    OUTER_TERMINAL_ENV
        .iter()
        .any(|name| key == OsStr::new(name))
}

/// The variables that identify phux to a pane's program.
pub(super) fn pane_identity() -> [(OsString, OsString); 2] {
    [
        ("TERM_PROGRAM".into(), TERM_PROGRAM.into()),
        ("TERM_PROGRAM_VERSION".into(), TERM_PROGRAM_VERSION.into()),
    ]
}

#[cfg(test)]
mod tests {
    use super::super::{LaunchCommand, inherit_on_this_thread};
    use super::*;

    fn value(command: &LaunchCommand, key: &str) -> Option<String> {
        command
            .get_env(key)
            .map(|value| value.to_string_lossy().into_owned())
    }

    #[test]
    fn panes_say_phux_and_drop_the_outer_terminal() {
        inherit_on_this_thread(vec![
            ("TERM_PROGRAM".into(), "iTerm.app".into()),
            ("TERM_PROGRAM_VERSION".into(), "3.5".into()),
            ("ITERM_SESSION_ID".into(), "w0t0p0:x".into()),
            ("LC_TERMINAL".into(), "iTerm2".into()),
            ("KITTY_WINDOW_ID".into(), "3".into()),
            ("HOME".into(), "/home/me".into()),
        ]);
        let command = LaunchCommand::new("sh");
        assert_eq!(value(&command, "TERM_PROGRAM").as_deref(), Some("phux"));
        assert_eq!(
            value(&command, "TERM_PROGRAM_VERSION").as_deref(),
            Some(TERM_PROGRAM_VERSION)
        );
        assert!(!TERM_PROGRAM_VERSION.is_empty());
        for gone in ["ITERM_SESSION_ID", "LC_TERMINAL", "KITTY_WINDOW_ID"] {
            assert_eq!(value(&command, gone), None, "{gone}");
        }
        assert_eq!(value(&command, "HOME").as_deref(), Some("/home/me"));
    }

    #[test]
    fn an_explicit_launch_env_still_wins() {
        inherit_on_this_thread(vec![("TERM_PROGRAM".into(), "iTerm.app".into())]);
        let mut command = LaunchCommand::new("sh");
        command.env("TERM_PROGRAM", "custom");
        assert_eq!(value(&command, "TERM_PROGRAM").as_deref(), Some("custom"));
    }

    #[test]
    fn every_listed_key_is_recognised() {
        for key in OUTER_TERMINAL_ENV {
            assert!(is_outer_terminal_key(OsStr::new(key)), "{key}");
        }
        assert!(!is_outer_terminal_key(OsStr::new("TERM")));
        assert!(!is_outer_terminal_key(OsStr::new("COLORTERM")));
    }
}
