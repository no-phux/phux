use std::collections::BTreeSet;
use std::path::{Component, Path};

use super::PluginManifestError;

const PLUGIN_ID_MAX_CHARS: usize = 120;
const ENTRY_ID_MAX_CHARS: usize = 120;

pub(super) fn normalize_command(command: &[String]) -> Result<Vec<String>, PluginManifestError> {
    if command.is_empty() {
        return Err(PluginManifestError::Invalid(
            "plugin command must not be empty".to_owned(),
        ));
    }
    command
        .iter()
        .map(|part| non_empty(part, "plugin command part"))
        .collect()
}

pub(super) fn normalize_id(
    value: &str,
    allow_dot: bool,
    label: &str,
) -> Result<String, PluginManifestError> {
    let value = value.trim();
    let valid = !value.is_empty()
        && value.len() <= PLUGIN_ID_MAX_CHARS
        && !reserved_path_id(value, label)
        && value.chars().all(|ch| {
            ch.is_ascii_alphanumeric()
                || ch == '_'
                || ch == '-'
                || ch == ':'
                || (allow_dot && ch == '.')
        });
    if valid {
        Ok(value.to_owned())
    } else {
        Err(PluginManifestError::Invalid(format!("invalid {label}")))
    }
}

/// Plugin ids and startup ids are path components under `plugin-startup/`.
/// A dot-only id (`.` or `..`) escapes that directory. `server` collides
/// with files the supervisor writes beside the sidecar.
fn reserved_path_id(value: &str, label: &str) -> bool {
    if !matches!(
        label,
        "plugin id" | "plugin startup id" | "plugin lua script name"
    ) {
        return false;
    }
    value.eq_ignore_ascii_case("server") || value.chars().all(|ch| ch == '.')
}

pub(super) fn non_empty(value: &str, label: &str) -> Result<String, PluginManifestError> {
    let value = value.trim().to_owned();
    if value.is_empty() {
        Err(PluginManifestError::Invalid(format!("{label} is required")))
    } else {
        Ok(value)
    }
}

pub(super) fn trim_optional(value: &str) -> Option<String> {
    let value = value.trim().to_owned();
    (!value.is_empty()).then_some(value)
}

pub(super) fn reject_duplicate_ids<'a>(
    ids: impl IntoIterator<Item = &'a str>,
    label: &str,
) -> Result<(), PluginManifestError> {
    let mut seen = BTreeSet::new();
    for id in ids {
        if id.len() > ENTRY_ID_MAX_CHARS || !seen.insert(id) {
            return Err(PluginManifestError::Invalid(format!(
                "duplicate {label} id '{id}'"
            )));
        }
    }
    Ok(())
}

/// `entry` is a relative, `/`-separated path to a `.{extension}` file under the
/// root, every step of it a real directory or file: a symlink is refused,
/// as the loaders skip one.
pub(super) fn check_plugin_file(
    entry: &str,
    plugin_root: &Path,
    extension: &str,
    label: &str,
) -> Result<(), PluginManifestError> {
    let path = Path::new(entry);
    let plain = !entry.is_empty()
        && !entry.contains('\\')
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_)))
        && entry.split('/').all(|part| !part.is_empty());
    if !plain {
        return Err(PluginManifestError::Invalid(format!(
            "{label} {} must be a relative path under the plugin root",
            phux_protocol::text::quoted(entry)
        )));
    }
    if path.extension().and_then(|ext| ext.to_str()) != Some(extension) {
        return Err(PluginManifestError::Invalid(format!(
            "{label} {} must be a .{extension} file",
            phux_protocol::text::quoted(entry)
        )));
    }
    let mut at = plugin_root.to_path_buf();
    let steps: Vec<_> = path.components().collect();
    for (index, step) in steps.iter().enumerate() {
        at.push(step);
        let last = index + 1 == steps.len();
        let kind = std::fs::symlink_metadata(&at).map(|meta| meta.file_type());
        let fits = match &kind {
            Ok(kind) if last => kind.is_file(),
            Ok(kind) => kind.is_dir(),
            Err(_) => false,
        };
        if !fits {
            let why = match kind {
                Ok(kind) if kind.is_symlink() => "is a symlink",
                Ok(_) if last => "is not a regular file",
                Ok(_) => "is not a directory",
                Err(_) => "does not exist",
            };
            return Err(PluginManifestError::Invalid(format!(
                "{label} {}: {} {why}",
                phux_protocol::text::quoted(entry),
                at.display()
            )));
        }
    }
    Ok(())
}
