//! Your own themes: every Ghostty theme file (extensionless or `.ghostty`),
//! iTerm preset (`.itermcolors`) and `OpenCode` theme (`.json`) in
//! `$XDG_CONFIG_HOME/phux/themes/`. Each is a theme named after its file,
//! with the id `file:<name>`; an `OpenCode` file with both modes is two,
//! `<name>` and `<name>-light`. Two files of one name are one theme: the
//! first in file name order, so a Ghostty file before an iTerm preset.
//!
//! The folder is read again while Rune runs: save a file and the theme it
//! makes is on screen within a second, so a theme can be written by eye.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use rune::Waker;

use super::Theme;

/// The most theme files the folder reads, so a huge folder can't hold up
/// the launch.
const MAX_FILES: usize = 256;

/// How often the worker looks for a saved theme file.
const CHECK_EVERY: Duration = Duration::from_secs(1);

/// The folder's themes as last read; `None` until the first read.
static CURRENT: Mutex<Option<&'static [Theme]>> = Mutex::new(None);

/// The folder's themes, in file name order. Tests never read the real one.
pub(crate) fn folder() -> &'static [Theme] {
    let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    current.get_or_insert_with(|| leak(dir().map_or_else(Vec::new, |dir| read_in(&dir))))
}

/// Read the folder again. True when a theme in it changed.
fn refresh(dir: &Path) -> bool {
    let mut current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    reread(&mut current, dir)
}

/// Put what `dir` holds now in `current`. True when that changed it.
fn reread(current: &mut Option<&'static [Theme]>, dir: &Path) -> bool {
    let fresh = read_in(dir);
    if current.is_some_and(|shown| shown == fresh) {
        return false;
    }
    *current = Some(leak(fresh));
    true
}

/// Wake Rune whenever a theme file is saved, added or removed.
pub(super) fn watch(waker: Waker) {
    let Some(dir) = dir() else {
        return;
    };
    std::thread::spawn(move || {
        let mut seen = stamp(&dir);
        loop {
            std::thread::sleep(CHECK_EVERY);
            let now = stamp(&dir);
            if now != seen && refresh(&dir) {
                waker();
            }
            seen = now;
        }
    });
}

/// What the folder holds, cheaply: each file's name, size and save time.
/// A change to any is a reason to read the folder again.
fn stamp(dir: &Path) -> Vec<(PathBuf, u64, Option<SystemTime>)> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut files: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let meta = entry.metadata().ok()?;
            Some((entry.path(), meta.len(), meta.modified().ok()))
        })
        .collect();
    files.sort();
    files
}

// ponytail: each saved change leaks the folder's themes (~100 bytes each)
// so settings keep their `&'static Theme`; owned themes in Settings if
// anyone ever saves thousands of times in one run.
fn leak(themes: Vec<Theme>) -> &'static [Theme] {
    Box::leak(themes.into_boxed_slice())
}

/// One `&'static str` per distinct name, however often the folder is read.
fn intern(name: String) -> &'static str {
    static NAMES: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut names = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let known = names.get_or_insert_with(HashSet::new);
    let kept = known.get(name.as_str()).copied().unwrap_or_else(|| {
        let leaked: &'static str = Box::leak(name.into_boxed_str());
        known.insert(leaked);
        leaked
    });
    drop(names);
    kept
}

/// The themes folder beside the config file.
fn dir() -> Option<PathBuf> {
    if cfg!(test) {
        return None;
    }
    let config = phux_config_core::loader::config_path();
    Some(config.parent()?.join("themes"))
}

/// The themes in `dir`, one per name.
fn read_in(dir: &Path) -> Vec<Theme> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    let mut ids = HashSet::new();
    paths
        .iter()
        .filter_map(|path| Some((path, theme_file(path)?)))
        // Counted as read, whether or not each turns out a theme.
        .take(MAX_FILES)
        .flat_map(|(path, (stem, parse))| read(path, stem, parse))
        .filter(|theme| ids.insert(theme.id))
        .collect()
}

/// How a theme file reads: its themes, each with the suffix its name takes.
type Parse = fn(&str) -> Vec<(&'static str, Theme)>;

fn ghostty(text: &str) -> Vec<(&'static str, Theme)> {
    super::ghostty::parse(text)
        .map(|t| ("", t))
        .into_iter()
        .collect()
}

fn iterm(text: &str) -> Vec<(&'static str, Theme)> {
    super::iterm::parse(text)
        .map(|t| ("", t))
        .into_iter()
        .collect()
}

/// The name and reader of a theme file at `path`, by its name alone;
/// `None` for a hidden file or another kind.
fn theme_file(path: &Path) -> Option<(&str, Parse)> {
    let stem = path.file_stem()?.to_str()?;
    if stem.starts_with('.') {
        return None;
    }
    let parse: Parse = match path.extension().and_then(|e| e.to_str()) {
        None | Some("ghostty") => ghostty,
        Some("itermcolors") => iterm,
        Some("json") => super::opencode::parse,
        Some(_) => return None,
    };
    Some((stem, parse))
}

/// The themes `parse` reads from the file at `path`, named after `stem`;
/// none for a file that isn't one, or isn't regular (`read_config` refuses
/// a FIFO).
fn read(path: &Path, stem: &str, parse: Parse) -> Vec<Theme> {
    let Some(text) = super::read_config(path) else {
        return Vec::new();
    };
    parse(&text)
        .into_iter()
        .map(|(suffix, theme)| Theme {
            id: intern(format!("file:{stem}{suffix}")),
            name: intern(format!("{stem}{suffix}")),
            ..theme
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_theme_file_is_a_theme_and_nothing_else_is() {
        let dir = std::env::temp_dir().join(format!("phux-rune-themes-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a"), "background = #101010\nforeground = #e0e0e0").unwrap();
        std::fs::write(
            dir.join("b.itermcolors"),
            include_str!("iterm/solarized-dark.itermcolors"),
        )
        .unwrap();
        std::fs::write(
            dir.join("c.txt"),
            "background = #101010\nforeground = #e0e0e0",
        )
        .unwrap();
        std::fs::write(dir.join("d.ghostty"), "font-size = 14").unwrap();
        std::fs::write(dir.join(".hidden"), "background = #000\nforeground = #fff").unwrap();
        #[cfg(unix)]
        {
            let fifo = dir.join("pipe");
            let made = std::process::Command::new("mkfifo").arg(&fifo).status();
            assert!(made.is_ok_and(|s| s.success()), "a FIFO to skip");
        }
        let themes = read_in(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        let ids: Vec<_> = themes.iter().map(|t| (t.id, t.name)).collect();
        assert_eq!(ids, [("file:a", "a"), ("file:b", "b")]);
        assert_eq!(themes[1].background, 0x00_2b36);
    }

    fn scratch(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("phux-rune-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// `nord` and `nord.itermcolors` would both be `file:nord`: the first
    /// in file name order is the theme, the other is not a second one.
    #[test]
    fn two_files_of_one_name_are_one_theme() {
        let dir = scratch("theme-names");
        std::fs::write(
            dir.join("nord"),
            "background = #101010\nforeground = #e0e0e0",
        )
        .unwrap();
        std::fs::write(
            dir.join("nord.itermcolors"),
            include_str!("iterm/solarized-dark.itermcolors"),
        )
        .unwrap();
        let themes = read_in(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(
            themes.len(),
            1,
            "{:?}",
            themes.iter().map(|t| t.id).collect::<Vec<_>>()
        );
        assert_eq!(themes[0].id, "file:nord");
        assert_eq!(themes[0].background, 0x10_1010, "the Ghostty file's");
    }

    /// The cap counts theme files read, not themes found: files that read
    /// as no theme still use it up.
    #[test]
    fn the_cap_counts_files_read() {
        let dir = scratch("theme-cap");
        for n in 0..MAX_FILES {
            std::fs::write(dir.join(format!("{n:04}")), "font-size = 14").unwrap();
        }
        std::fs::write(
            dir.join("zzzz"),
            "background = #101010\nforeground = #e0e0e0",
        )
        .unwrap();
        let themes = read_in(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(themes.is_empty(), "the file past the cap is never read");
    }

    /// An `OpenCode` file with both modes is a dark and a light theme, and a
    /// file read twice keeps its names.
    #[test]
    fn an_opencode_file_is_a_theme_per_mode() {
        let dir = scratch("theme-opencode");
        std::fs::write(
            dir.join("dusk.json"),
            r##"{"theme": {
                "error": "#ff8080", "success": "#99ffe4", "warning": "#ffc799", "info": "#80b0ff", "secondary": "#c080ff", "accent": "#80e0e0",
                "text": {"dark": "#e0e0e0", "light": "#101010"},
                "background": {"dark": "#101010", "light": "#ffffff"}
            }}"##,
        )
        .unwrap();
        let (themes, again) = (read_in(&dir), read_in(&dir));
        std::fs::remove_dir_all(&dir).unwrap();
        let ids: Vec<_> = themes.iter().map(|t| (t.id, t.dark)).collect();
        assert_eq!(ids, [("file:dusk", true), ("file:dusk-light", false)]);
        assert!(std::ptr::eq(themes[0].id, again[0].id), "one name, kept");
    }

    /// Saving a file changes the folder's stamp, and only a change that
    /// makes a different theme counts as one.
    #[test]
    fn a_saved_file_is_a_new_stamp() {
        let dir = scratch("theme-stamp");
        let before = stamp(&dir);
        std::fs::write(dir.join("a"), "background = #101010\nforeground = #e0e0e0").unwrap();
        let after = stamp(&dir);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_ne!(before, after);
        assert!(stamp(&dir).is_empty(), "no folder, nothing to read");
    }

    /// A saved file is a new theme under the same id; a read that finds
    /// the same colours changes nothing.
    #[test]
    fn a_saved_file_replaces_its_theme_and_an_unchanged_folder_does_not() {
        let dir = scratch("theme-reread");
        let file = dir.join("mine");
        std::fs::write(&file, "background = #101010\nforeground = #e0e0e0").unwrap();
        let mut current = None;
        assert!(reread(&mut current, &dir), "the first read");
        assert!(!reread(&mut current, &dir), "nothing was saved");
        let before = current.unwrap()[0];
        std::fs::write(&file, "background = #202020\nforeground = #e0e0e0").unwrap();
        assert!(reread(&mut current, &dir), "the save");
        std::fs::remove_dir_all(&dir).unwrap();
        let after = current.unwrap()[0];
        assert_eq!((before.id, after.id), ("file:mine", "file:mine"));
        assert_eq!(
            (before.background, after.background),
            (0x10_1010, 0x20_2020)
        );
    }

    #[test]
    fn no_folder_is_no_themes() {
        assert!(read_in(Path::new("/nonexistent/phux/themes")).is_empty());
    }
}
