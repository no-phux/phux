//! Resolve each config layer once, before snapshotting the plugin catalog.
use phux_config::{Config, ConfigError};
use std::path::Path;

pub(super) fn load(path: &Path) -> Result<Config, ConfigError> {
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        Err(error) => return Err(ConfigError::Io(error)),
    };
    phux_config::parse_with_defaults(&text, path)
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
        assert_eq!(source.keybindings, expected.keybindings);
        let catalog = crate::attach::plugin_catalog::snapshot(&source, &path);
        for file in [
            &path,
            &temp.path().join("layer.toml"),
            &temp.path().join("phux-plugin.toml"),
        ] {
            std::fs::remove_file(file).unwrap();
        }
        let mut settings =
            super::super::TuiSettings::strict_catalog(&source, &path, catalog).unwrap();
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
        assert_eq!(load(&path).unwrap().keybindings, expected.keybindings);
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
