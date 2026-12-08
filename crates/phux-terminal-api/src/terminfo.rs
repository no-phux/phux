//! `xterm-phux`, the terminfo entry phux ships, and how a pane's `TERM` is
//! chosen when `defaults.term = "auto"`.
//!
//! `auto` gives a pane `xterm-phux` only when the entry is installed where
//! ncurses looks for it, so a program never starts under a `TERM` its
//! machine cannot describe; otherwise it falls back to `xterm-256color`.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The entry's primary name.
pub const NAME: &str = "xterm-phux";

/// The entry's source, as `tic -x` compiles it.
pub const SOURCE: &str = include_str!("../terminfo/xterm-phux.terminfo");

/// The `defaults.term` value that picks [`NAME`] when it is installed.
pub const AUTO: &str = "auto";

/// The `TERM` `auto` falls back to: universal, and without the kitty
/// keyboard advertisement that breaks htop.
pub const FALLBACK: &str = "xterm-256color";

/// Why a pane gets the `TERM` it gets.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// `defaults.term` names a terminal outright.
    Configured,
    /// `auto`, and the entry is installed.
    Installed,
    /// `auto`, and the entry is not installed.
    NotInstalled,
}

impl Reason {
    /// The stable spelling `phux terminfo status --json` prints.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Configured => "configured",
            Self::Installed => "installed",
            Self::NotInstalled => "not-installed",
        }
    }
}

/// The `TERM` for `configured` (a `defaults.term` value), and why.
#[must_use]
pub fn resolve(configured: &str) -> (String, Reason) {
    resolve_with(configured, installed().is_some())
}

/// [`resolve`] with the installation check answered.
#[must_use]
pub fn resolve_with(configured: &str, installed: bool) -> (String, Reason) {
    match (configured == AUTO, installed) {
        (false, _) => (configured.to_owned(), Reason::Configured),
        (true, true) => (NAME.to_owned(), Reason::Installed),
        (true, false) => (FALLBACK.to_owned(), Reason::NotInstalled),
    }
}

/// The compiled entry this process's ncurses would load, if any.
#[must_use]
pub fn installed() -> Option<PathBuf> {
    let env = |key: &str| std::env::var_os(key).filter(|value| !value.is_empty());
    search_dirs(env("TERMINFO"), env("HOME"), env("TERMINFO_DIRS"))
        .into_iter()
        .find_map(|dir| compiled_in(&dir))
}

/// `dir/x/xterm-phux` (Linux) or `dir/78/xterm-phux` (macOS), if present.
#[must_use]
pub fn compiled_in(dir: &Path) -> Option<PathBuf> {
    let first = NAME.as_bytes()[0];
    [
        dir.join(char::from(first).to_string()).join(NAME),
        dir.join(format!("{first:02x}")).join(NAME),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

/// Where ncurses looks, in its order: `$TERMINFO`, `~/.terminfo`,
/// `$TERMINFO_DIRS`, then the system directories.
fn search_dirs(
    terminfo: Option<OsString>,
    home: Option<OsString>,
    terminfo_dirs: Option<OsString>,
) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = terminfo.map(PathBuf::from).into_iter().collect();
    dirs.extend(home.map(|home| PathBuf::from(home).join(".terminfo")));
    if let Some(list) = terminfo_dirs {
        dirs.extend(std::env::split_paths(&list).filter(|dir| !dir.as_os_str().is_empty()));
    }
    dirs.extend(
        [
            "/etc/terminfo",
            "/lib/terminfo",
            "/usr/share/terminfo",
            "/usr/lib/terminfo",
            "/usr/local/share/terminfo",
            "/opt/homebrew/share/terminfo",
        ]
        .map(PathBuf::from),
    );
    dirs
}

/// The capability names [`SOURCE`] declares (`am`, `colors`, `Smulx`).
#[must_use]
pub fn capability_names(source: &str) -> Vec<&str> {
    source
        .lines()
        .filter(|line| line.starts_with(char::is_whitespace))
        .map(str::trim)
        .filter_map(|cap| cap.split(['=', '#', ',']).next())
        .filter(|name| !name.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_entry_carries_what_xterm_256color_cannot_say() {
        let caps = capability_names(SOURCE);
        for cap in [
            "Smulx", "Setulc", "Sync", "BD", "BE", "Ss", "Se", "Tc", "setrgbf",
        ] {
            assert!(caps.contains(&cap), "{cap} missing from xterm-phux");
        }
    }

    #[test]
    fn the_entry_does_not_advertise_what_breaks_ncurses_or_names_the_outer_terminal() {
        let caps = capability_names(SOURCE);
        for cap in ["fullkbd", "XR", "xr"] {
            assert!(!caps.contains(&cap), "{cap} must stay out of xterm-phux");
        }
        let names = SOURCE
            .lines()
            .find(|line| !line.starts_with('#') && !line.starts_with(char::is_whitespace))
            .expect("a names line");
        assert!(names.starts_with("xterm-phux|"), "{names}");
    }

    #[test]
    fn auto_picks_the_entry_only_when_it_is_installed() {
        assert_eq!(
            resolve_with(AUTO, true),
            (NAME.to_owned(), Reason::Installed)
        );
        assert_eq!(
            resolve_with(AUTO, false),
            ("xterm-256color".to_owned(), Reason::NotInstalled)
        );
        assert_eq!(
            resolve_with("ghostty", false),
            ("ghostty".to_owned(), Reason::Configured)
        );
    }

    #[test]
    fn a_compiled_entry_is_found_in_either_directory_layout() {
        let dir = std::env::temp_dir().join(format!("phux-terminfo-{}", std::process::id()));
        assert_eq!(compiled_in(&dir), None);
        for layout in ["x", "78"] {
            let sub = dir.join(layout);
            std::fs::create_dir_all(&sub).expect("mkdir");
            std::fs::write(sub.join(NAME), b"compiled").expect("write");
            assert_eq!(compiled_in(&dir), Some(sub.join(NAME)));
            std::fs::remove_dir_all(&sub).expect("cleanup");
        }
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn ncurses_order_puts_the_override_and_home_first() {
        let dirs = search_dirs(
            Some("/ti".into()),
            Some("/home/me".into()),
            Some("/a:/b".into()),
        );
        assert_eq!(
            dirs[..4],
            [
                PathBuf::from("/ti"),
                PathBuf::from("/home/me/.terminfo"),
                PathBuf::from("/a"),
                PathBuf::from("/b"),
            ]
        );
    }
}
