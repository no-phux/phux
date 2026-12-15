//! Settling the merged `[keybindings]` tables (key modes included) across
//! config layers: the newest spelling of a key wins, and `"none"` unbinds it.

use std::collections::{BTreeMap, BTreeSet};

use super::{KeyChord, parse_chord_sequence};

/// The action that removes a binding: `"x" = "none"` unbinds `x`, shipped
/// defaults included.
pub const UNBIND_ACTION: &str = "none";

/// The binding table plugin manifest `keys` merge into.
const PREFIX_TABLE: &str = "prefix-table";

/// Binding tables under `[keybindings]`, as they are spelled in TOML.
const BINDING_TABLES: [&str; 2] = ["global", PREFIX_TABLE];

/// The table of key-mode binding tables (`[keybindings.modes.<name>]`).
const MODES: &str = "modes";

/// Settle the merged binding tables, returning the prefix-table keys that
/// `"none"` unbound as chord sequences ([`KeybindingsCfg::unbound`]).
///
/// Spellings of one key set in different
/// layers (`"X"` in the defaults, `"S-x"` in yours) are one binding, and the
/// later layer's wins; spellings tied in one layer stay for the resolver to
/// report. Then every `"none"` binding is removed. Provenance forgets every
/// removed entry.
///
/// [`KeybindingsCfg::unbound`]: crate::KeybindingsCfg::unbound
pub fn settle_bindings(
    merged: &mut toml::Table,
    provenance: &mut crate::ConfigProvenance,
) -> BTreeSet<Vec<KeyChord>> {
    settle_all(merged, provenance).prefix
}

#[derive(Default)]
pub(crate) struct Unbound {
    pub prefix: BTreeSet<Vec<KeyChord>>,
    pub direct: BTreeSet<(Option<String>, Vec<KeyChord>)>,
}

pub(crate) fn settle_all(
    merged: &mut toml::Table,
    provenance: &mut crate::ConfigProvenance,
) -> Unbound {
    let mut removed = Unbound::default();
    let Some(toml::Value::Table(keybindings)) = merged.get_mut("keybindings") else {
        return removed;
    };
    for name in BINDING_TABLES {
        let Some(toml::Value::Table(table)) = keybindings.get_mut(name) else {
            continue;
        };
        let unbound = settle_table(table, &format!("keybindings.{name}"), provenance);
        if name == PREFIX_TABLE {
            removed.prefix = unbound.collect();
        } else {
            removed.direct.extend(unbound.map(|seq| (None, seq)));
        }
    }
    // Each key mode's table settles on its own: a mode's `"none"` unbinds
    // the key in that mode only.
    if let Some(toml::Value::Table(modes)) = keybindings.get_mut(MODES) {
        for (mode, table) in modes.iter_mut() {
            if let toml::Value::Table(table) = table {
                let table_path = crate::layer::child_path(&format!("keybindings.{MODES}"), mode);
                let unbound = settle_table(table, &table_path, provenance);
                removed
                    .direct
                    .extend(unbound.map(|seq| (Some(mode.clone()), seq)));
            }
        }
    }
    if keybindings.get("defaults").and_then(toml::Value::as_bool) == Some(false) {
        drop_shipped(keybindings, provenance);
    }
    removed
}

/// The layer the embedded defaults merge at.
const SHIPPED_LAYER: usize = 0;

/// The escape hatch `defaults = false` keeps until your layers bind it.
const ESCAPE_HATCH: &str = "command-palette";

/// `[keybindings] defaults = false`: remove every binding only the shipped
/// layer set, except its [`ESCAPE_HATCH`] keys while no layer of yours binds
/// that action. A key mode left empty goes, with its shipped options.
fn drop_shipped(keybindings: &mut toml::Table, provenance: &mut crate::ConfigProvenance) {
    let mut tables: Vec<(String, &mut toml::Table)> = Vec::new();
    let mut modes = None;
    for (name, value) in keybindings.iter_mut() {
        let toml::Value::Table(table) = value else {
            continue;
        };
        if BINDING_TABLES.contains(&name.as_str()) {
            tables.push((format!("keybindings.{name}"), table));
        } else if name == MODES {
            modes = Some(table);
        }
    }
    for (mode, table) in modes.into_iter().flat_map(|modes| modes.iter_mut()) {
        if let toml::Value::Table(table) = table {
            tables.push((crate::layer::child_path("keybindings.modes", mode), table));
        }
    }
    let shipped = |provenance: &crate::ConfigProvenance, path: &str, binding: &str| {
        binding_layer(provenance, path, binding) == Some(SHIPPED_LAYER)
    };
    let hatch_rebound = tables.iter().any(|(path, table)| {
        table.iter().any(|(binding, value)| {
            action_name(value) == Some(ESCAPE_HATCH) && !shipped(provenance, path, binding)
        })
    });
    for (path, table) in &mut tables {
        let doomed: Vec<String> = table
            .iter()
            .filter(|(binding, value)| {
                shipped(provenance, path, binding)
                    && (hatch_rebound || action_name(value) != Some(ESCAPE_HATCH))
            })
            .map(|(binding, _)| binding.clone())
            .collect();
        for binding in &doomed {
            remove_binding(table, path, binding, provenance);
        }
    }
    let emptied: Vec<String> = match keybindings.get(MODES) {
        Some(toml::Value::Table(modes)) => modes
            .iter()
            .filter(|(_, table)| table.as_table().is_some_and(toml::Table::is_empty))
            .map(|(mode, _)| mode.clone())
            .collect(),
        _ => Vec::new(),
    };
    for mode in emptied {
        if let Some(toml::Value::Table(modes)) = keybindings.get_mut(MODES) {
            modes.remove(&mode);
        }
        if let Some(toml::Value::Table(options)) = keybindings.get_mut("mode-options")
            && shipped(provenance, "keybindings.mode-options", &mode)
        {
            remove_binding(options, "keybindings.mode-options", &mode, provenance);
        }
    }
}

/// Settle one binding table: drop spellings a later layer replaced, then
/// every `"none"`. Returns the bindings `"none"` removed.
fn settle_table(
    table: &mut toml::Table,
    table_path: &str,
    provenance: &mut crate::ConfigProvenance,
) -> impl Iterator<Item = Vec<KeyChord>> + use<> {
    let shadowed = shadowed_spellings(table, table_path, provenance);
    // A `"none"` another layer's spelling replaced unbinds nothing.
    let unbound: Vec<String> = table
        .iter()
        .filter(|(binding, value)| is_unbind(value) && !shadowed.contains(binding))
        .map(|(binding, _)| binding.clone())
        .collect();
    for binding in shadowed.iter().chain(&unbound) {
        remove_binding(table, table_path, binding, provenance);
    }
    unbound
        .into_iter()
        .filter_map(|key| parse_chord_sequence(&key).ok())
}

/// Drop `binding` from `table` and every provenance entry under it.
fn remove_binding(
    table: &mut toml::Table,
    table_path: &str,
    binding: &str,
    provenance: &mut crate::ConfigProvenance,
) {
    table.remove(binding);
    let path = crate::layer::child_path(table_path, binding);
    let nested = format!("{path}.");
    provenance
        .keys
        .retain(|key, _| key != &path && !key.starts_with(&nested));
}

/// Bindings another spelling of the same key replaced from a later layer.
fn shadowed_spellings(
    table: &toml::Table,
    table_path: &str,
    provenance: &crate::ConfigProvenance,
) -> Vec<String> {
    let mut by_key: BTreeMap<Vec<KeyChord>, Vec<(usize, &String)>> = BTreeMap::new();
    for binding in table.keys() {
        if let Ok(sequence) = parse_chord_sequence(binding) {
            let layer = binding_layer(provenance, table_path, binding).unwrap_or(0);
            by_key.entry(sequence).or_default().push((layer, binding));
        }
    }
    let mut shadowed = Vec::new();
    for spellings in by_key.values() {
        let newest = spellings.iter().map(|(layer, _)| *layer).max().unwrap_or(0);
        shadowed.extend(
            spellings
                .iter()
                .filter(|(layer, _)| *layer < newest)
                .map(|(_, binding)| (*binding).clone()),
        );
    }
    shadowed
}

/// The newest layer that set any leaf of `binding` in the table at
/// `table_path` (`keybindings.prefix-table`), or `None` when no layer did.
#[must_use]
pub fn binding_layer(
    provenance: &crate::ConfigProvenance,
    table_path: &str,
    binding: &str,
) -> Option<usize> {
    let path = crate::layer::child_path(table_path, binding);
    let nested = format!("{path}.");
    provenance
        .keys
        .iter()
        .filter(|(key, _)| **key == path || key.starts_with(&nested))
        .map(|(_, origin)| origin.layer)
        .max()
}

/// `"none"`, bare or as `{ action = "none" }`.
fn is_unbind(value: &toml::Value) -> bool {
    action_name(value) == Some(UNBIND_ACTION)
}

/// A binding's action name, bare or as `{ action = "..." }`.
fn action_name(value: &toml::Value) -> Option<&str> {
    match value {
        toml::Value::String(name) => Some(name.as_str()),
        toml::Value::Table(table) => table.get("action").and_then(toml::Value::as_str),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ck, layered};
    use super::super::{Feed, ResolvedAction, Resolver};

    fn resolves(resolver: &mut Resolver, chords: &[&str]) -> Option<ResolvedAction> {
        let (last, init) = chords.split_last()?;
        for chord in init {
            assert_eq!(resolver.feed(ck(chord)), Feed::Partial);
        }
        match resolver.feed(ck(last)) {
            Feed::Resolved(action) => Some(action),
            _ => None,
        }
    }

    #[test]
    fn none_unbinds_a_shipped_binding() {
        let cfg = layered("[keybindings.prefix-table]\nx = \"none\"\n");
        assert!(!cfg.keybindings.prefix_table.contains_key("x"));
        let (mut resolver, diags) = Resolver::new_lenient(&cfg.keybindings);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(resolves(&mut resolver, &["C-a", "x"]), None);
        assert!(resolves(&mut resolver, &["C-a", "z"]).is_some());
    }

    #[test]
    fn the_config_remembers_which_prefix_keys_none_unbound() {
        let cfg = layered(
            "[keybindings.prefix-table]\n\"S-x\" = \"none\"\n\"g s\" = { action = \"none\" }\n\
             [keybindings.global]\n\"M-Enter\" = \"none\"\n",
        );
        let unbound: std::collections::BTreeSet<_> = ["X", "g s"]
            .iter()
            .map(|keys| super::parse_chord_sequence(keys).expect("parses"))
            .collect();
        assert_eq!(cfg.keybindings.unbound, unbound);
    }

    #[test]
    fn a_none_a_later_layer_rebinds_is_not_unbound() {
        let dir = std::env::temp_dir().join(format!("phux-settle-{}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("temp dir");
        std::fs::write(
            dir.join("base.toml"),
            "[keybindings.prefix-table]\nX = \"none\"\n",
        )
        .expect("writes base");
        let cfg = crate::parse_with_defaults(
            "extends = [\"base.toml\"]\n[keybindings.prefix-table]\n\"S-x\" = \"toggle-zoom\"\n",
            &dir.join("config.toml"),
        )
        .expect("layered config parses");
        std::fs::remove_dir_all(&dir).ok();
        assert!(
            cfg.keybindings.unbound.is_empty(),
            "{:?}",
            cfg.keybindings.unbound
        );
        assert!(cfg.keybindings.prefix_table.contains_key("S-x"));
    }

    #[test]
    fn another_spelling_from_a_later_layer_replaces_the_shipped_binding() {
        let cfg = layered("[keybindings.prefix-table]\n\"S-x\" = \"toggle-zoom\"\n");
        assert!(!cfg.keybindings.prefix_table.contains_key("X"));
        let (mut resolver, diags) = Resolver::new_lenient(&cfg.keybindings);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(
            resolves(&mut resolver, &["C-a", "X"]).map(|a| a.action),
            Some("toggle-zoom".to_owned())
        );
    }

    #[test]
    fn two_spellings_in_one_layer_still_conflict() {
        let cfg =
            layered("[keybindings.global]\n\"M-A\" = \"detach\"\n\"M-S-a\" = \"toggle-zoom\"\n");
        let (_, diags) = Resolver::new_lenient(&cfg.keybindings);
        assert_eq!(diags.len(), 1, "{diags:?}");
    }

    #[test]
    fn defaults_false_keeps_only_your_bindings_and_the_palette() {
        let cfg = layered(
            "[keybindings]\ndefaults = false\n[keybindings.prefix-table]\nd = \"detach\"\n",
        );
        let kb = &cfg.keybindings;
        let mut keys: Vec<&str> = kb.prefix_table.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(keys, [":", "?", "Space", "d"]);
        assert!(kb.modes.is_empty() && kb.mode_options.is_empty(), "{kb:?}");
        let (mut resolver, diags) = Resolver::new_lenient(kb);
        assert!(diags.is_empty(), "{diags:?}");
        assert_eq!(resolves(&mut resolver, &["C-a", "x"]), None);
        // Binding the palette yourself takes the shipped way out away.
        let cfg = layered(
            "[keybindings]\ndefaults = false\n[keybindings.global]\n\"M-p\" = \"command-palette\"\n",
        );
        assert!(cfg.keybindings.prefix_table.is_empty(), "{cfg:?}");
        assert_eq!(cfg.keybindings.global.len(), 1);
    }

    #[test]
    fn provenance_forgets_removed_bindings() {
        let (table, provenance) = crate::merged_config_with_provenance(
            "[keybindings.prefix-table]\nx = \"none\"\n\"S-x\" = \"toggle-zoom\"\n",
            std::path::Path::new("config.toml"),
        )
        .expect("merges");
        let prefix_table = table["keybindings"]["prefix-table"]
            .as_table()
            .expect("table");
        assert!(!prefix_table.contains_key("x") && !prefix_table.contains_key("X"));
        assert!(!provenance.keys.contains_key("keybindings.prefix-table.x"));
        assert!(!provenance.keys.contains_key("keybindings.prefix-table.X"));
        assert!(provenance.keys.contains_key("keybindings.prefix-table.S-x"));
    }
}
