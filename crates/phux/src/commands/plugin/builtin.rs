//! `phux plugin enable|disable` for a built-in plugin: the switch is its
//! `[builtin-plugins]` key, not a `[[plugins]]` table.

use std::path::Path;

use phux_config::plugin::builtin;
use toml_edit::{DocumentMut, Item, Table, value};

use super::registry::{load_registry_from_path, own_index};

/// The built-in `id` names: its short name (`continuum`), or the plugin id
/// of a loaded built-in the config file does not list itself.
pub(super) fn target(doc: &DocumentMut, config_path: &Path, id: &str) -> Option<&'static str> {
    if let Some(name) = builtin::BUILTIN_PLUGINS.iter().find(|name| **name == id) {
        return Some(name);
    }
    let entry = load_registry_from_path(config_path)
        .ok()?
        .into_iter()
        .find(|entry| entry.manifest.id == id)?;
    let name = builtin::name_of(&entry.manifest_path)?;
    own_index(doc, config_path, &entry.manifest_path)
        .is_none()
        .then_some(name)
}

/// Write `[builtin-plugins] name = enabled` into `doc`.
pub(super) fn set(doc: &mut DocumentMut, name: &str, enabled: bool) -> Result<(), String> {
    let table = doc
        .entry("builtin-plugins")
        .or_insert_with(|| Item::Table(Table::new()))
        .as_table_like_mut()
        .ok_or("`builtin-plugins` in the config file is not a table")?;
    table.insert(name, value(enabled));
    Ok(())
}

/// After switching a built-in on, publish the bundled snapshot it loads
/// from, so the next config read (this server's reload) finds it. The
/// caller (`plugin::run`) already holds the store's writer fence.
pub(super) fn publish(config_path: &Path) -> Result<(), String> {
    let config = phux_config::loader::load_from(config_path).map_err(|err| err.to_string())?;
    crate::commands::config::bundled::ensure_builtins_held(&config).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_adds_the_table_or_updates_the_key() {
        let mut doc: DocumentMut = "[defaults]\nshell = \"zsh\"\n".parse().unwrap();
        set(&mut doc, "continuum", true).unwrap();
        set(&mut doc, "continuum", false).unwrap();
        set(&mut doc, "usage", true).unwrap();
        let text = doc.to_string();
        assert!(text.contains("[builtin-plugins]\ncontinuum = false\nusage = true\n"));
        assert!(text.starts_with("[defaults]\nshell = \"zsh\"\n"));
    }

    #[test]
    fn short_name_is_a_target_without_reading_the_registry() {
        let doc = DocumentMut::new();
        assert_eq!(
            target(&doc, Path::new("/nowhere/config.toml"), "usage"),
            Some("usage")
        );
        assert_eq!(
            target(&doc, Path::new("/nowhere/config.toml"), "not-shipped"),
            None
        );
    }
}
