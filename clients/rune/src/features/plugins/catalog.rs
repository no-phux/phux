//! One generation supplies every native contribution, including portable keys.
use phux_plugin::catalog::{CatalogSnapshot, Contribution};
use phux_plugin::{ConfiguredAction, ConfiguredLink};
use std::path::Path;

pub(crate) struct Loaded {
    pub(crate) snapshot: CatalogSnapshot,
    pub(crate) keys: crate::keys::Keymap,
}

impl Loaded {
    pub(crate) fn read(path: &Path, generation: u64) -> Result<Self, String> {
        let config = phux_config::loader::load_from(path).map_err(|e| e.to_string())?;
        let problems =
            crate::keys::bind(&config.rune.keys, config.rune.key_defaults != Some(false));
        if !problems.is_empty() {
            return Err(format!("[rune.keys] {}", problems.join("; ")));
        }
        let snapshot = CatalogSnapshot::from_entries(path, &config.plugins, generation);
        let mut keys = crate::keys::Keymap::from_file(&config.rune);
        plugin_defaults(&mut keys, &snapshot);
        Ok(Self { snapshot, keys })
    }
}

/// Each plugin's portable shortcut, where `keys` leaves its chord free.
pub(crate) fn plugin_defaults(keys: &mut crate::keys::Keymap, snapshot: &CatalogSnapshot) {
    for portable in snapshot.effective_shortcuts(&keys.occupied()) {
        keys.plugin_default(
            &portable.shortcut,
            &portable.action.plugin,
            &portable.action.local,
        );
    }
}

pub(crate) fn actions(snapshot: &CatalogSnapshot) -> Vec<ConfiguredAction> {
    snapshot
        .entries
        .iter()
        .filter_map(|entry| {
            let Contribution::Action(action) = &entry.contribution else {
                return None;
            };
            Some(ConfiguredAction {
                plugin: entry.id.plugin.clone(),
                id: entry.id.local.clone(),
                title: action.title.clone(),
            })
        })
        .collect()
}

pub(crate) fn links(snapshot: &CatalogSnapshot) -> Vec<ConfiguredLink> {
    snapshot
        .entries
        .iter()
        .filter_map(|entry| {
            let Contribution::Link(handler) = &entry.contribution else {
                return None;
            };
            Some(ConfiguredLink {
                plugin: entry.id.plugin.clone(),
                plugin_root: entry.plugin_root.clone(),
                handler: handler.clone(),
            })
        })
        .collect()
}

pub(crate) fn diagnostics(snapshot: &CatalogSnapshot) -> Vec<String> {
    snapshot.entries.iter().filter_map(|entry| {
        let reason = match &entry.contribution {
            Contribution::Theme(_) => "Phux does not yet adapt external plugin-theme directories; native built-in, Ghostty and Omarchy themes remain available.",
            Contribution::Widget(widget) if !matches!(widget.kind.as_str(), "exec" | "text") => "Phux implements exec/text plugin widgets, not this terminal-status-specific widget kind.",
            Contribution::Profile(profile) if !profile.agents.is_empty() || !profile.events.is_empty() => "The app's native profile launcher composes panes only; agent/event activation belongs to the shared activation owner.",
            _ => return None,
        };
        Some(format!("{:?}/{:?}: {reason}", entry.id.plugin, entry.id.local))
    }).collect()
}

pub(crate) fn surfaces(snapshot: &CatalogSnapshot) -> phux_plugin::widgets::ConfiguredSurfaces {
    phux_plugin::widgets::ConfiguredSurfaces {
        sidebar: phux_plugin::sidebar::specs_from_manifests(&snapshot.manifests),
        widgets: phux_plugin::widgets::widgets_from_manifests(&snapshot.manifests),
    }
}
