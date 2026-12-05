//! TUI projection of the shared, generation-scoped contribution catalog.
use phux_config::keybind::Resolver;
use phux_config::{Action, Config, KeybindingsCfg};
use phux_plugin::catalog::{CatalogSnapshot, CatalogStatus, Contribution};

pub(crate) fn snapshot(cfg: &Config, path: &std::path::Path) -> CatalogSnapshot {
    CatalogSnapshot::from_entries(path, &cfg.plugins, 1)
}

/// All consumers project the same platform-filtered generation, not independent loaders.
pub(crate) fn manifests(catalog: &CatalogSnapshot) -> Vec<phux_config::plugin::PluginManifest> {
    let mut manifests = catalog.manifests.clone();
    for manifest in &mut manifests {
        manifest
            .panes
            .retain(|pane| phux_config::plugin::platforms_allow(pane.platforms.as_deref()));
        manifest
            .links
            .retain(|link| phux_config::plugin::platforms_allow(link.platforms.as_deref()));
    }
    manifests
}

pub(crate) fn validate(catalog: &CatalogSnapshot) -> Result<(), String> {
    let failures: Vec<_> = catalog
        .rows
        .iter()
        .filter(|row| {
            row.enabled && matches!(row.status, CatalogStatus::Invalid | CatalogStatus::Conflict)
        })
        .map(|row| {
            format!(
                "{}: {}",
                row.manifest_path.display(),
                row.diagnostics.join("; ")
            )
        })
        .collect();
    if failures.is_empty() {
        Ok(())
    } else {
        Err(failures.join("\n"))
    }
}

/// Portable chords live in the global table. Resolver validation catches semantic
/// aliases and prefixes as well as literal collisions; existing user bindings win.
pub(crate) fn merge_shortcuts(kb: &mut KeybindingsCfg, catalog: &CatalogSnapshot) {
    for entry in &catalog.entries {
        let Contribution::Action(action) = &entry.contribution else {
            continue;
        };
        let Some(shortcut) = &action.shortcut else {
            continue;
        };
        let key = tui_chord(shortcut);
        if kb.global.contains_key(&key) {
            continue;
        }
        let resolved = phux_config::plugin::actions::PluginActionEntry {
            plugin_id: entry.id.plugin.clone(),
            plugin_name: String::new(),
            action_id: action.id.clone(),
            title: action.title.clone(),
            keys: None,
        }
        .resolved_action();
        kb.global.insert(
            key.clone(),
            Action::Parameterized(phux_config::ParamAction {
                action: resolved.action,
                args: resolved.args,
            }),
        );
        if Resolver::new(kb).is_err() {
            kb.global.remove(&key);
        }
    }
}

#[cfg(test)]
mod tests;

fn tui_chord(shortcut: &str) -> String {
    shortcut
        .split('+')
        .map(|part| match part {
            "ctrl" => "C",
            "alt" => "M",
            "shift" => "S",
            "super" => "D",
            key => key,
        })
        .collect::<Vec<_>>()
        .join("-")
}
