use super::{herdr_layer_to_starter, merged_layers, rewrite_retired_distro_layer};
use std::path::Path;

/// Binding tables replace whole entries.
#[test]
fn a_rebound_key_drops_the_replaced_bindings_arguments() {
    let defaults =
        "[keybindings.prefix-table]\n\"0\" = { action = \"select-window\", index = 0 }\n";
    let user = "[keybindings.prefix-table]\n\"0\" = { action = \"toggle-zoom\" }\n";
    let (merged, provenance) =
        merged_layers(defaults, user, Path::new("config.toml")).expect("merges");
    let entry = merged["keybindings"]["prefix-table"]["0"]
        .as_table()
        .expect("table binding");
    assert_eq!(
        entry.get("action").and_then(toml::Value::as_str),
        Some("toggle-zoom")
    );
    assert!(
        !entry.contains_key("index"),
        "stale argument leaked: {entry:?}"
    );
    assert!(
        !provenance
            .keys
            .contains_key("keybindings.prefix-table.\"0\".index")
    );
}

#[test]
fn a_missing_herdr_layer_loads_the_starter_beside_it() {
    assert_eq!(
        herdr_layer_to_starter(Path::new("/tmp/not-a-distro/herdr.toml")),
        None
    );
    let dir = tempfile::tempdir().expect("tempdir");
    let distros = dir.path().join("distros");
    std::fs::create_dir_all(distros.join("starter")).expect("starter dir");
    std::fs::create_dir_all(distros.join("herdr")).expect("herdr dir");
    let starter = distros.join("starter").join("starter.toml");
    std::fs::write(&starter, "defaults.history-limit = 12345\n").expect("starter.toml");
    let herdr = distros.join("herdr").join("herdr.toml");

    let user = dir.path().join("config.toml");
    let input = format!("extends = [\"{}\"]\n", herdr.display());
    let (merged, _) = merged_layers("", &input, &user).expect("retired path still loads");
    assert_eq!(
        merged["defaults"]["history-limit"].as_integer(),
        Some(12345)
    );

    // A still-present herdr stub wins unchanged.
    std::fs::write(&herdr, "defaults.history-limit = 7\n").expect("stub");
    assert_eq!(rewrite_retired_distro_layer(&herdr), herdr);
}

#[test]
fn external_layers_consume_the_aggregate_read_budget() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("config.toml");
    let input = "extends = ['layer.toml']\n";
    let layer = "[defaults]\nhistory-limit = 123\n";
    std::fs::write(dir.path().join("layer.toml"), layer).expect("layer");
    let bytes = input.len() + layer.len();
    assert!(super::merged_with_budget("", input, &root, Some(bytes - 1), None).is_err());
    let (bounded, _) =
        super::merged_with_budget("", input, &root, Some(bytes), None).expect("exact budget");
    let (unbounded, _) = merged_layers("", input, &root).expect("ordinary load");
    assert_eq!(bounded, unbounded);
    assert_eq!(bounded["defaults"]["history-limit"].as_integer(), Some(123));
}

#[test]
fn external_layers_respect_the_loaded_source_file_cap() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("config.toml");
    let input = "extends = ['layer.toml']\n";
    let layer = dir.path().join("layer.toml");
    std::fs::write(&root, input).expect("root");
    std::fs::write(&layer, format!("# {}\n", "x".repeat(80))).expect("layer");
    let error = super::loaded_config_sources(&root, Some(64)).expect_err("external cap");
    assert!(matches!(
        error,
        crate::ConfigError::LayerRead { layer: path, source, .. }
            if path == layer && source.kind() == std::io::ErrorKind::FileTooLarge
    ));
}

#[test]
fn a_shared_external_layer_is_charged_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path().join("config.toml");
    let input = "extends = ['left.toml', 'right.toml']\n";
    let branch = "extends = ['shared.toml']\n";
    let shared = "[defaults]\nhistory-limit = 123\n";
    std::fs::write(dir.path().join("left.toml"), branch).expect("left");
    std::fs::write(dir.path().join("right.toml"), branch).expect("right");
    std::fs::write(dir.path().join("shared.toml"), shared).expect("shared");
    let bytes = input.len() + 2 * branch.len() + shared.len();
    let (merged, _) =
        super::merged_with_budget("", input, &root, Some(bytes), None).expect("unique layers");
    assert_eq!(merged["defaults"]["history-limit"].as_integer(), Some(123));
    assert!(super::merged_with_budget("", input, &root, Some(bytes - 1), None).is_err());
}
