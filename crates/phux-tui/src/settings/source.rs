//! One ordinary shared layer fold, retaining global unbindings that the typed
//! Config otherwise discards. No config/layer/manifest reread in native builders.
use phux_config::{Config, ConfigError, keybind::KeyChord};
use std::{collections::BTreeSet, path::Path};

pub(super) struct Source {
    pub cfg: Config,
    pub global_unbound: BTreeSet<KeyChord>,
}
pub(super) fn load(path: &Path) -> Result<Source, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(ConfigError::Io(error)),
    };
    let (mut table, mut provenance) =
        phux_config_core::layer::merged_layers(phux_config::DEFAULT_CONFIG_TOML, &text, path)?;
    let global_unbound = crate::attach::plugin_catalog::raw_unbindings(&table);
    let prefix_unbound = phux_config::keybind::settle_bindings(&mut table, &mut provenance);
    // Use the native schema deserializer on the already-settled full table.
    // parse_with_defaults here would resurrect default bindings removed by none.
    let normalized = toml::to_string(&table)
        .map_err(|error| ConfigError::parse(path, &text, None, error.to_string()))?;
    let mut cfg = phux_config::parse_str(&normalized, path)?;
    cfg.keybindings.unbound = prefix_unbound;
    Ok(Source {
        cfg,
        global_unbound,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use phux_config::keybind::{Feed, parse_chord};
    fn files(root: &Path) -> std::path::PathBuf {
        std::fs::write(root.join("phux-plugin.toml"), "id='test.fold'\nname='Fold'\nversion='0.1.0'\nmin_phux_version='0.0.2'\n[[actions]]\nid='run'\ntitle='Run'\ncommand=['true']\nkeys='g r'\nshortcut='ctrl+alt+9'\n").unwrap();
        let path = root.join("config.toml");
        std::fs::write(
            root.join("layer.toml"),
            "[keybindings.global]\n'M-C-9'='none'\n[keybindings.prefix-table]\n'g r'='none'\n",
        )
        .unwrap();
        std::fs::write(
            &path,
            "extends=['layer.toml']\n[[plugins]]\nmanifest='phux-plugin.toml'\n",
        )
        .unwrap();
        path
    }
    #[test]
    fn portable_native_fold_matches_shared_loader_and_keeps_alias_unbindings_without_rereads() {
        let temp = tempfile::tempdir().unwrap();
        let path = files(temp.path());
        let expected = phux_config::loader::load_from(&path).unwrap();
        let source = load(&path).unwrap();
        assert_eq!(source.cfg.keybindings, expected.keybindings);
        let catalog = crate::attach::plugin_catalog::snapshot(&source.cfg, &path);
        for file in [
            &path,
            &temp.path().join("layer.toml"),
            &temp.path().join("phux-plugin.toml"),
        ] {
            std::fs::remove_file(file).unwrap();
        }
        let mut settings = super::super::TuiSettings::strict_catalog(
            &source.cfg,
            &path,
            catalog,
            &source.global_unbound,
        )
        .unwrap();
        assert!(matches!(
            settings.resolver.feed(parse_chord("C-M-9").unwrap()),
            Feed::NoMatch
        ));
        assert!(!settings.keybindings.prefix_table.contains_key("g r"));
        assert!(
            settings
                .keybindings
                .unbound
                .contains(&phux_config::keybind::parse_chord_sequence("g r").unwrap())
        );
        assert_eq!(
            settings.plugin_actions.len(),
            1,
            "unbinding does not unregister the palette action"
        );
    }
    #[test]
    fn portable_newer_semantic_alias_binding_wins_and_lua_unbind_blocks_defaults() {
        let temp = tempfile::tempdir().unwrap();
        let path = files(temp.path());
        let config = std::fs::read_to_string(&path).unwrap();
        std::fs::write(
            &path,
            format!("{config}\n[keybindings.global]\n'C-M-9'='next-pane'\n"),
        )
        .unwrap();
        let expected = phux_config::loader::load_from(&path).unwrap();
        assert_eq!(load(&path).unwrap().cfg.keybindings, expected.keybindings);
        let mut settings = super::super::TuiSettings::load_strict(&path).unwrap();
        let Feed::Resolved(action) = settings.resolver.feed(parse_chord("C-M-9").unwrap()) else {
            panic!("native alias binding")
        };
        assert_eq!(action.action, "next-pane");
        std::fs::write(
            &path,
            "[[plugins]]\nmanifest='phux-plugin.toml'\n[lua]\ninit='init.lua'\n",
        )
        .unwrap();
        std::fs::write(temp.path().join("init.lua"), "rex.unbind('ctrl+alt+9')\n").unwrap();
        let mut settings = super::super::TuiSettings::load_strict(&path).unwrap();
        assert!(matches!(
            settings.resolver.feed(parse_chord("C-M-9").unwrap()),
            Feed::NoMatch
        ));
    }
}
