//! `AppleScript`: what `packaging/phux.sdef` declares. Its commands (`run
//! command`, `new session`, `show`, `perform`) are `NSScriptCommand`
//! subclasses named in the sdef's `<cocoa class>`; Cocoa scripting makes
//! one per Apple event and calls `performDefaultImplementation`, on the main
//! thread, and each hands the window in front the same call its palette command or
//! Finder service makes (`mac`). Its objects (`session`, `action` and the
//! application's `current session`) are read from the [`View`] the window
//! publishes each poll (`objects`). The Shortcuts actions
//! (`macos/Intents`) hand the window the same requests (`intents`), and
//! `--check-applescript` has the app script itself (`check`).
//!
//! Folders and session names come from another process, so a folder must be
//! a directory here, and a command line only ever runs as typed into a new
//! tab's shell. macOS asks the person before another app may send these.
//!
//! A script that launched the app arrives before the server's sessions are
//! known, so each command waits for them as an opened folder does: Cocoa
//! scripting suspends it, and it resumes once it ran, with its result, or
//! with the script's error when it couldn't.

use std::path::PathBuf;

use crate::keys::Shortcut;

#[cfg(target_os = "macos")]
mod check;
#[cfg(target_os = "macos")]
mod intents;
#[cfg(target_os = "macos")]
mod mac;
#[cfg(target_os = "macos")]
mod objects;
mod queue;
#[cfg(test)]
mod tests;

#[cfg(target_os = "macos")]
pub(crate) use check::Check;
#[cfg(target_os = "macos")]
pub(crate) use mac::register;
pub(crate) use queue::Script;

/// What a script asked for, once its arguments were read.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) enum Request {
    Run {
        line: String,
        folder: Option<PathBuf>,
    },
    NewSession {
        name: Option<String>,
        folder: Option<PathBuf>,
    },
    Show {
        session: Option<String>,
    },
    /// Show the session a script holds as an object: by its id, since another
    /// may have its name by now.
    ShowSession {
        id: String,
        name: String,
    },
    /// A palette command, as `perform` names it.
    Perform(Shortcut),
}

impl Request {
    /// The session's id, when it was asked for by one.
    fn id(&self) -> Option<&str> {
        match self {
            Self::ShowSession { id, .. } => Some(id),
            _ => None,
        }
    }
}

/// A session as a script sees it: the server's id for it while it is open,
/// and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Session {
    pub id: String,
    pub name: String,
}

/// What the window lists, as scripts read it: its sessions in the order the
/// window shows them, and the one on screen.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct View {
    pub sessions: Vec<Session>,
    pub current: Option<String>,
}

/// Hand scripts what the window lists now. Main thread.
#[cfg_attr(not(target_os = "macos"), allow(clippy::needless_pass_by_value))]
pub(super) fn publish(view: View) {
    #[cfg(target_os = "macos")]
    objects::publish(view);
    #[cfg(not(target_os = "macos"))]
    let _ = view;
}

/// The actions `perform` runs: every command the palette offers, by its
/// `[rune.keys]` name and its title.
pub(crate) fn actions() -> impl Iterator<Item = &'static crate::keys::Command> {
    crate::keys::COMMANDS
        .iter()
        .filter(|command| command.listed)
}

/// The action a script named, by its name (`split-right`) or its title
/// (`Split Right`), in any case and with or without a trailing ellipsis.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(super) fn action_named(text: &str) -> Result<Shortcut, String> {
    let bare = |title: &str| {
        let title = title.trim();
        let title = title.strip_suffix('…').unwrap_or(title);
        title
            .strip_suffix("...")
            .unwrap_or(title)
            .trim()
            .to_lowercase()
    };
    let wanted = bare(text);
    actions()
        .find(|command| command.id() == wanted || bare(command.title) == wanted)
        .map(|command| command.action)
        .ok_or_else(|| format!("No phux action is called {}.", text.trim()))
}

/// A folder argument: an existing directory, as a `file` or a POSIX path.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn folder(path: Option<String>) -> Result<Option<PathBuf>, String> {
    let Some(path) = path else { return Ok(None) };
    let path = PathBuf::from(path);
    if path.is_absolute() && path.is_dir() {
        Ok(Some(path))
    } else {
        Err(format!("{} isn't a folder on this Mac.", path.display()))
    }
}

/// A command line or session name: not blank, no NUL.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn words(text: Option<String>) -> Option<String> {
    text.filter(|t| !t.trim().is_empty() && !t.contains('\0'))
}
