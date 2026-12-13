//! End-to-end coverage for `phux config show --layers`:
//! the provenance view over a real on-disk `extends` stack, in its
//! `--json` form.

use tempfile::TempDir;

use crate::common::run_with_xdg;

/// Write a two-file stack under `$XDG_CONFIG_HOME/phux`: a distro
/// layer that overrides one leaf and appends a status widget, and a
/// user config that extends it and overrides another leaf.
fn write_stack(tmp: &TempDir) -> std::path::PathBuf {
    let config_dir = tmp.path().join("xdg").join("phux");
    std::fs::create_dir_all(&config_dir).expect("create config dir");
    std::fs::write(
        config_dir.join("distro.toml"),
        r#"
[defaults]
history-limit = 2222

[status]
right-append = [{ kind = "time", format = "%H:%M" }]
"#,
    )
    .expect("write distro layer");
    std::fs::write(
        config_dir.join("config.toml"),
        r#"
extends = ["distro.toml"]

[keybindings]
prefix = "C-b"
"#,
    )
    .expect("write config");
    tmp.path().join("xdg")
}

#[test]
fn config_show_layers_json_is_a_stable_document() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = write_stack(&tmp);

    let (code, stdout, stderr) = run_with_xdg(&["config", "show", "--layers", "--json"], &xdg);

    assert_eq!(code, 0, "stderr={stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    assert_eq!(value["schema_version"], 1);
    assert!(
        value["config_path"]
            .as_str()
            .expect("config_path is a string")
            .ends_with("phux/config.toml")
    );

    let layers = value["layers"].as_array().expect("layers array");
    assert_eq!(layers.len(), 3);
    assert_eq!(layers[0]["index"], 1);
    assert_eq!(layers[0]["kind"], "defaults");
    assert_eq!(layers[0]["path"], serde_json::Value::Null);
    assert_eq!(layers[1]["kind"], "extended");
    assert!(
        layers[1]["path"]
            .as_str()
            .expect("layer path")
            .ends_with("distro.toml")
    );
    assert_eq!(layers[2]["kind"], "user");

    let keys = value["keys"].as_array().expect("keys array");
    let entry = |key: &str| {
        keys.iter()
            .find(|entry| entry["key"] == key)
            .unwrap_or_else(|| panic!("entry for `{key}`"))
    };
    assert_eq!(entry("keybindings.prefix")["layer"], 3);
    assert_eq!(
        entry("keybindings.prefix")["element_layers"],
        serde_json::Value::Null
    );
    assert_eq!(entry("defaults.history-limit")["layer"], 2);
    assert_eq!(entry("defaults.term")["layer"], 1);
    assert_eq!(
        entry("status.right")["element_layers"],
        serde_json::json!([1, 1, 1, 1, 2])
    );
}

#[test]
fn config_show_layers_without_a_config_file_is_all_defaults() {
    let tmp = TempDir::new().expect("tempdir");
    // No config file at all: every key attributes to the defaults
    // layer and the stack still lists the (absent) user file last.
    let (code, stdout, stderr) = run_with_xdg(
        &["config", "show", "--layers", "--json"],
        &tmp.path().join("xdg"),
    );

    assert_eq!(code, 0, "stderr={stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("stdout is JSON");
    let layers = value["layers"].as_array().expect("layers array");
    assert_eq!(layers.len(), 2, "defaults + (empty) user file");
    let keys = value["keys"].as_array().expect("keys array");
    assert!(!keys.is_empty());
    assert!(keys.iter().all(|entry| entry["layer"] == 1));
}

/// `[defaults.env]` values are secrets: every view names the variable
/// and none prints its value (#3439).
#[test]
fn config_show_hides_defaults_env_values() {
    let tmp = TempDir::new().expect("tempdir");
    let config_dir = tmp.path().join("xdg").join("phux");
    std::fs::create_dir_all(&config_dir).expect("create config dir");
    std::fs::write(
        config_dir.join("config.toml"),
        "[defaults.env]\nTOKEN = \"abc\"\n",
    )
    .expect("write config");

    for args in [
        &["config", "show"][..],
        &["config", "show", "--layers"],
        &["config", "show", "--layers", "--json"],
    ] {
        let (code, stdout, stderr) = run_with_xdg(args, &tmp.path().join("xdg"));
        assert_eq!(code, 0, "{args:?}: stderr={stderr}");
        assert!(
            stdout.contains("TOKEN"),
            "{args:?} names the variable:\n{stdout}"
        );
        assert!(
            !stdout.contains("abc"),
            "{args:?} leaks the value:\n{stdout}"
        );
    }
}
