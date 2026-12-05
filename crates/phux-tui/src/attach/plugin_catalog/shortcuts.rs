//! Native chord admission around the shared portable first-wins policy.
use phux_config::{
    Action, KeybindingsCfg,
    keybind::{KeyChord, Resolver, parse_chord_sequence},
};
use phux_plugin::catalog::{CatalogSnapshot, Contribution};
use std::collections::BTreeSet;
use std::path::Path;

pub(crate) fn merge_shortcuts(
    kb: &mut KeybindingsCfg,
    catalog: &CatalogSnapshot,
    unbound: &BTreeSet<KeyChord>,
) {
    let mut occupied = unbound.clone();
    occupied.extend(kb.global.keys().filter_map(|key| single_chord(key)));
    let canonical = catalog
        .entries
        .iter()
        .filter_map(|entry| {
            let Contribution::Action(action) = &entry.contribution else {
                return None;
            };
            let shortcut = action.shortcut.as_ref()?;
            let chord = single_chord(&tui_chord(shortcut))?;
            occupied.contains(&chord).then(|| shortcut.clone())
        })
        .collect();
    for binding in catalog.effective_shortcuts(&canonical) {
        let key = tui_chord(&binding.shortcut);
        let action = phux_config::plugin::actions::PluginActionEntry {
            plugin_id: binding.action.plugin,
            plugin_name: String::new(),
            action_id: binding.action.local,
            title: String::new(),
            keys: None,
        }
        .resolved_action();
        kb.global.insert(
            key.clone(),
            Action::Parameterized(phux_config::ParamAction {
                action: action.action,
                args: action.args,
            }),
        );
        if Resolver::new(kb).is_err() {
            kb.global.remove(&key);
        }
    }
}

/// The typed config currently retains only prefix-table unbindings. Recover
/// global `none` from the SAME shared layer resolver, never a second manifest
/// registry or an ad-hoc extends parser. Lua's explicit global unbinds also win.
pub(crate) fn global_unbindings(
    path: Option<&Path>,
    lua: Option<&phux_lua::worker::Loaded>,
) -> Result<BTreeSet<KeyChord>, String> {
    let mut blocked = path
        .map(configured_unbindings)
        .transpose()?
        .unwrap_or_default();
    if let Some(lua) = lua {
        blocked.extend(
            lua.unbound
                .iter()
                .filter(|key| key.mode.is_none())
                .filter_map(|key| single_chord(&key.to_phux())),
        );
    }
    Ok(blocked)
}

fn configured_unbindings(path: &Path) -> Result<BTreeSet<KeyChord>, String> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(error.to_string()),
    };
    let (table, _) =
        phux_config_core::layer::merged_layers(phux_config::DEFAULT_CONFIG_TOML, &text, path)
            .map_err(|error| error.to_string())?;
    Ok(raw_unbindings(&table))
}

fn raw_unbindings(table: &toml::Table) -> BTreeSet<KeyChord> {
    let Some(global) = table
        .get("keybindings")
        .and_then(toml::Value::as_table)
        .and_then(|table| table.get("global"))
        .and_then(toml::Value::as_table)
    else {
        return BTreeSet::new();
    };
    global
        .iter()
        .filter(|(_, value)| value.as_str() == Some("none"))
        .filter_map(|(key, _)| single_chord(key))
        .collect()
}
fn single_chord(key: &str) -> Option<KeyChord> {
    let sequence = parse_chord_sequence(key).ok()?;
    (sequence.len() == 1).then(|| sequence[0])
}
pub(super) fn tui_chord(shortcut: &str) -> String {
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
