//! Logical owner directories and physical immutable stores may be different.
use super::support::{TestHome, write_fixture_plugin};

#[cfg(unix)]
#[test]
fn builtin_list_and_inspect_verify_selector_at_logical_owner_through_symlink_store() {
    let home = TestHome::new();
    let owner = home.xdg_data.join("phux");
    let physical = home.scratch.join("extension-store");
    std::fs::create_dir_all(&physical).unwrap();
    std::fs::create_dir_all(&owner).unwrap();
    std::os::unix::fs::symlink(&physical, home.plugins_dir()).unwrap();
    let legacy = owner.join("distros/starter");
    std::fs::create_dir_all(&legacy).unwrap();
    std::fs::write(legacy.join(".phux-bundled"), "old").unwrap();
    let (code, _, error) = home.run(&["config", "distro", "use", "starter"]);
    assert_eq!(code, 0, "{error}");
    assert!(owner.join(phux_config::distro::BUNDLED_POINTER).is_file());
    assert!(
        !physical
            .parent()
            .unwrap()
            .join(phux_config::distro::BUNDLED_POINTER)
            .exists()
    );
    for action in ["list", "inspect"] {
        let (code, output, error) = home.run(&["plugin", action, "--json"]);
        assert_eq!(code, 0, "{error}");
        let value: serde_json::Value = serde_json::from_str(&output).unwrap();
        assert_eq!(value["package_observer"]["available"], true);
        let rows = value["health"]["plugins"].as_array().unwrap();
        assert!(!rows.is_empty());
        for row in rows {
            assert_eq!(row["package"]["value"]["state"], "installed", "{row}");
            assert!(
                std::path::Path::new(row["package"]["value"]["root"].as_str().unwrap())
                    .starts_with(physical.canonicalize().unwrap())
            );
            assert_eq!(
                row["package"]["value"]["revision"].as_str().unwrap().len(),
                64
            );
            assert!(row["frontend_version"]["value"].is_null());
        }
    }
}

#[test]
fn list_keeps_original_manifest_label_and_escapes_version_controls_in_text() {
    let home = TestHome::new();
    let root = home
        .config_toml()
        .parent()
        .unwrap()
        .join("plugins/relative");
    write_fixture_plugin(&root, "example.relative", "0.1.0", "0.0.1", "");
    let manifest = root.join("phux-plugin.toml");
    let text = std::fs::read_to_string(&manifest)
        .unwrap()
        .replace("0.1.0", "0.1.0\\u001b]52;test\\u0007");
    std::fs::write(manifest, text).unwrap();
    let label = "./plugins/relative/phux-plugin.toml";
    std::fs::write(
        home.config_toml(),
        format!("[[plugins]]\nmanifest='{label}'\n"),
    )
    .unwrap();
    let (code, output, error) = home.run(&["plugin", "list", "--json"]);
    assert_eq!(code, 0, "{error}");
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["plugins"][0]["manifest"], label);
    let (code, output, error) = home.run(&["plugin", "list"]);
    assert_eq!(code, 0, "{error}");
    assert!(!output.contains('\u{1b}'));
    assert!(!output.contains('\u{7}'));
    assert!(output.contains("\\u001b"));
}
