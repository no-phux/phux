//! Your own themes: every Ghostty theme file (extensionless or `.ghostty`)
//! and iTerm preset (`.itermcolors`) in `$XDG_CONFIG_HOME/phux/themes/`,
//! read once at launch. Each is a theme named after its file, with the id
//! `file:<name>`; Ghostty's own theme folder is one such file away.

use std::path::Path;
use std::sync::OnceLock;

use super::Theme;

/// The most files the folder may offer.
const MAX_THEMES: usize = 256;

/// The folder's themes, in file name order. Tests never read the real one.
pub(crate) fn folder() -> &'static [Theme] {
    static THEMES: OnceLock<Vec<Theme>> = OnceLock::new();
    THEMES.get_or_init(|| {
        if cfg!(test) {
            return Vec::new();
        }
        let config = phux_config_core::loader::config_path();
        config
            .parent()
            .map_or_else(Vec::new, |dir| read_in(&dir.join("themes")))
    })
}

/// The themes in `dir`.
fn read_in(dir: &Path) -> Vec<Theme> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path()).collect();
    paths.sort();
    paths
        .iter()
        .filter_map(|path| read(path))
        .take(MAX_THEMES)
        .collect()
}

/// The theme in the file at `path`; `None` for anything else, or for a
/// file that isn't regular (`read_config` refuses a FIFO).
fn read(path: &Path) -> Option<Theme> {
    let stem = path.file_stem()?.to_str()?;
    if stem.starts_with('.') {
        return None;
    }
    let extension = path.extension().and_then(|e| e.to_str());
    let parse = match extension {
        None | Some("ghostty") => super::ghostty::parse,
        Some("itermcolors") => super::iterm::parse,
        Some(_) => return None,
    };
    let theme = parse(&super::read_config(path)?)?;
    // Leaked once per file per launch, as the Ghostty config's theme is
    // held for the run: a theme lives as long as a pick of it can.
    let id: &'static str = Box::leak(format!("file:{stem}").into_boxed_str());
    let name: &'static str = Box::leak(stem.to_owned().into_boxed_str());
    Some(Theme { id, name, ..theme })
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

    #[test]
    fn no_folder_is_no_themes() {
        assert!(read_in(Path::new("/nonexistent/phux/themes")).is_empty());
    }
}
