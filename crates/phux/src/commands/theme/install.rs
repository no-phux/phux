//! Landing a theme in the managed theme directory: staged, checked, then
//! moved into place, and the theme files `phux theme install` converts.

use std::path::Path;

use phux_config::theme::{self, ThemeEntry, ThemeSource};

use super::ghostty;

/// Stage a theme with `stage`, check that it loads, and move it to
/// `<themes dir>/<name>` over a previous install of that name.
pub(super) fn land(
    themes_dir: &Path,
    name: &str,
    source: &str,
    stage: impl FnOnce(&Path) -> Result<(), String>,
) -> Result<(ThemeEntry, theme::ThemeColors), String> {
    let staging = themes_dir.join(format!(".staging-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let colors = stage(&staging).and_then(|()| {
        if !staging.join(theme::COLORS_FILE).is_file() {
            return Err(format!(
                "{source} has no {} at its root",
                theme::COLORS_FILE
            ));
        }
        theme::load_dir(&staging).map_err(|err| err.to_string())
    });
    let colors = match colors {
        Ok(colors) => colors,
        Err(err) => {
            let _ = std::fs::remove_dir_all(&staging);
            return Err(err);
        }
    };

    let final_dir = themes_dir.join(name);
    if final_dir.exists() {
        std::fs::remove_dir_all(&final_dir)
            .map_err(|err| format!("could not replace {}: {err}", final_dir.display()))?;
    }
    std::fs::rename(&staging, &final_dir)
        .map_err(|err| format!("could not move theme into {}: {err}", final_dir.display()))?;

    let entry = ThemeEntry {
        name: name.to_owned(),
        dir: Some(final_dir),
        source: ThemeSource::Installed,
    };
    Ok((entry, colors))
}

/// The themes in a theme file, each as a name suffix and its `colors.toml`:
/// an `OpenCode` theme (`.json`) is one per mode it draws, its light one
/// suffixed `-light` beside a dark one; anything else reads as Ghostty's.
pub(super) fn theme_file(file: &Path) -> Result<Vec<(&'static str, String)>, String> {
    let text = std::fs::read_to_string(file)
        .map_err(|err| format!("could not read {}: {err}", file.display()))?;
    let named = |err: String| format!("{}: {err}", file.display());
    if file.extension().is_none_or(|ext| ext != "json") {
        return Ok(vec![("", ghostty::colors_toml(&text).map_err(named)?)]);
    }
    let modes = theme::opencode::colors_toml(&text).map_err(named)?;
    let both = modes.len() > 1;
    Ok(modes
        .into_iter()
        .map(|(mode, colors)| {
            let light = both && mode == theme::ThemeMode::Light;
            (if light { "-light" } else { "" }, colors)
        })
        .collect())
}

pub(super) fn write_colors(staging: &Path, colors: &str) -> Result<(), String> {
    std::fs::create_dir_all(staging)
        .and_then(|()| std::fs::write(staging.join(theme::COLORS_FILE), colors))
        .map_err(|err| format!("could not write {}: {err}", staging.display()))
}
