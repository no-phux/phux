//! Native chord admission around the shared portable first-wins policy.
use phux_config::{
    Action, KeybindingsCfg,
    keybind::{KeyChord, Resolver, parse_chord_sequence},
};
use phux_plugin::catalog::CatalogSnapshot;
use std::collections::BTreeSet;

pub(crate) fn merge_shortcuts(
    kb: &mut KeybindingsCfg,
    catalog: &CatalogSnapshot,
    lua: Option<&phux_lua::worker::Loaded>,
) {
    let shortcuts = catalog.effective_shortcuts(&BTreeSet::new());
    if shortcuts.is_empty() {
        return;
    }
    let mut occupied = global_unbindings(kb, lua);
    occupied.extend(kb.global.keys().filter_map(|key| single_chord(key)));
    for binding in shortcuts {
        let key = tui_chord(&binding.shortcut);
        if single_chord(&key).is_some_and(|chord| !occupied.insert(chord)) {
            continue;
        }
        let action = phux_config::plugin::actions::plugin_action(
            binding.action.plugin,
            binding.action.local,
        );
        kb.global.insert(key.clone(), Action::Parameterized(action));
        if Resolver::new(kb).is_err() {
            kb.global.remove(&key);
        }
    }
}

/// Bindings and explicit global `none` were captured from the SAME shared
/// layer fold. Never reopen mutable config while installing portable defaults.
fn global_unbindings(
    kb: &KeybindingsCfg,
    lua: Option<&phux_lua::worker::Loaded>,
) -> BTreeSet<KeyChord> {
    let mut blocked: BTreeSet<_> = kb
        .unbound_direct
        .iter()
        .filter_map(|(mode, keys)| match (mode, keys.as_slice()) {
            (None, [key]) => Some(*key),
            _ => None,
        })
        .collect();
    if let Some(lua) = lua {
        blocked.extend(
            lua.unbound
                .iter()
                .filter(|key| key.mode.is_none())
                .filter_map(|key| single_chord(&key.to_phux())),
        );
    }
    blocked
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
