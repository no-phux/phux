use super::*;
use phux_config::keybind::{Feed, parse_chord};
use std::fmt::Write as _;

fn manifest(root: &std::path::Path, id: &str) -> std::path::PathBuf {
    let dir = root.join(id);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("phux-plugin.toml");
    std::fs::write(
        &path,
        format!(
            r#"id = "{id}"
name = "{id}"
version = "0.1.0"
min_phux_version = "0.0.2"
[[actions]]
id = "run"
title = "Run"
command = ["true"]
keys = "g r"
shortcut = "alt+ctrl+9"
[[panes]]
id = "board"
title = "Board"
command = ["cat"]
placement = "split"
"#
        ),
    )
    .unwrap();
    path
}
fn config(path: &std::path::Path, manifests: &[&std::path::Path], extra: &str) {
    let mut body = extra.to_owned();
    for manifest in manifests {
        writeln!(
            body,
            "\n[[plugins]]\nmanifest = {}",
            toml::Value::String(manifest.display().to_string())
        )
        .unwrap();
    }
    std::fs::write(path, body).unwrap();
}
fn invoked(settings: &mut crate::settings::TuiSettings) -> phux_config::keybind::ResolvedAction {
    let Feed::Resolved(action) = settings.resolver.feed(parse_chord("C-M-9").unwrap()) else {
        panic!("portable shortcut must resolve")
    };
    action
}

#[test]
fn portable_shortcuts_keep_plugin_order_and_semantic_user_overrides() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config.toml");
    let first = manifest(temp.path(), "first");
    let second = manifest(temp.path(), "second");
    config(&path, &[&first, &second], "");
    let mut settings = crate::settings::TuiSettings::load_strict(&path).unwrap();
    assert_eq!(
        invoked(&mut settings).args["plugin"].as_str(),
        Some("first")
    );
    assert_eq!(settings.catalog.rows.len(), 2);
    assert!(!settings.catalog.rows[1].diagnostics.is_empty());
    config(&path, &[&second, &first], "");
    settings.reload_in_place(&path).unwrap();
    assert_eq!(
        invoked(&mut settings).args["plugin"].as_str(),
        Some("second")
    );
    config(
        &path,
        &[&first, &second],
        "[keybindings.global]\n\"M-C-9\" = \"next-pane\"\n",
    );
    settings.reload_in_place(&path).unwrap();
    assert_eq!(invoked(&mut settings).action, "next-pane");
}

#[test]
fn invalid_reload_keeps_whole_generation_then_disable_removes_all_contributions() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("config.toml");
    let plugin = manifest(temp.path(), "working");
    config(&path, &[&plugin], "");
    let mut settings = crate::settings::TuiSettings::load_strict(&path).unwrap();
    let catalog = settings.catalog.clone();
    std::fs::write(&plugin, "not = [valid").unwrap();
    assert!(settings.reload_in_place(&path).is_err());
    assert_eq!(settings.catalog, catalog);
    assert_eq!(
        invoked(&mut settings).args["plugin"].as_str(),
        Some("working")
    );
    manifest(temp.path(), "working");
    std::fs::write(
        &path,
        format!(
            "[[plugins]]\nmanifest = {}\nenabled = false\n",
            toml::Value::String(plugin.display().to_string())
        ),
    )
    .unwrap();
    settings.reload_in_place(&path).unwrap();
    assert_eq!(settings.catalog.generation, catalog.generation + 1);
    assert!(settings.plugin_actions.is_empty() && settings.plugin_panes.is_empty());
    assert_eq!(settings.catalog.rows[0].status, CatalogStatus::Disabled);
    assert!(matches!(
        settings.resolver.feed(parse_chord("C-M-9").unwrap()),
        Feed::NoMatch
    ));
}

#[test]
fn portable_super_modifier_is_a_native_super_chord() {
    assert_eq!(tui_chord("ctrl+alt+shift+super+f"), "C-M-S-D-f");
    assert!(parse_chord(&tui_chord("super+f")).is_ok());
}
