//! `[builtin-plugins]`: first-party plugins compiled into phux, switched on
//! and off by short name, loaded from the bundled snapshot.
use super::support::{TestHome, repo_root};

/// It is on unless the person says otherwise.
const BROWSER: &str = "com.phux.browser";
/// So is this one, in the phux that has it. The one in Rust talks with
/// `OpenCode` itself.
const OPENCODE: &str = "com.phux.opencode-talk";
const CONTINUUM: &str = "com.phux.demo.continuum";

/// Those that are on, but for `OPENCODE`.
fn listed_ids(home: &TestHome) -> Vec<String> {
    let output = home.run_ok(&["plugin", "list", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    value["plugins"]
        .as_array()
        .unwrap()
        .iter()
        .map(|row| row["id"].as_str().unwrap().to_owned())
        .filter(|id| id != OPENCODE)
        .collect()
}

#[test]
fn opt_in_builtins_load_nothing_by_default() {
    let home = TestHome::new();
    assert!(listed_ids(&home).is_empty());
    assert!(
        !home
            .xdg_data
            .join("phux")
            .join(phux_config::distro::BUNDLED_POINTER)
            .exists(),
        "nothing switched on publishes nothing"
    );
}

#[test]
fn enable_by_name_loads_from_the_snapshot_and_disable_by_id_removes_it() {
    let home = TestHome::new();
    let output = home.run_ok(&["plugin", "enable", "continuum", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(value["builtin"]["name"], "continuum");
    assert_eq!(value["builtin"]["enabled"], true);
    let config = std::fs::read_to_string(home.config_toml()).unwrap();
    assert!(
        config.contains("[builtin-plugins]\ncontinuum = true\n"),
        "{config}"
    );
    assert_eq!(listed_ids(&home), [BROWSER, CONTINUUM]);

    let output = home.run_ok(&["plugin", "disable", CONTINUUM]);
    assert!(
        output.contains("built-in plugin continuum disabled"),
        "{output}"
    );
    let config = std::fs::read_to_string(home.config_toml()).unwrap();
    assert!(config.contains("continuum = false"), "{config}");
    assert_eq!(listed_ids(&home), [BROWSER]);
    home.run_ok(&["plugin", "disable", "browser"]);
    assert!(listed_ids(&home).is_empty());
}

#[test]
fn a_builtin_the_config_already_lists_loads_once() {
    let home = TestHome::new();
    home.run_ok(&["plugin", "enable", "continuum"]);
    let own = repo_root().join("plugins/continuum/phux-plugin.toml");
    std::fs::write(
        home.config_toml(),
        format!(
            "[builtin-plugins]\ncontinuum = true\n\n[[plugins]]\nmanifest = {:?}\n",
            own.display().to_string()
        ),
    )
    .unwrap();
    assert_eq!(listed_ids(&home), [CONTINUUM, BROWSER]);
    let output = home.run_ok(&["plugin", "list", "--json"]);
    let value: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(
        value["plugins"][0]["manifest"].as_str(),
        Some(own.display().to_string().as_str())
    );
}

#[test]
fn an_unknown_name_warns_and_loads_nothing() {
    let home = TestHome::new();
    std::fs::create_dir_all(home.config_toml().parent().unwrap()).unwrap();
    std::fs::write(home.config_toml(), "[builtin-plugins]\ncontinum = true\n").unwrap();
    let (code, output, error) = home.run(&["config", "check"]);
    assert_eq!(code, 0, "a newer phux may ship it: {output}{error}");
    let text = format!("{output}{error}");
    assert!(text.contains("builtin-plugins.continum"), "{text}");
    assert!(text.contains("did you mean `continuum`?"), "{text}");
    assert!(listed_ids(&home).is_empty());
    let (code, _, error) = home.run(&["plugin", "enable", "continum"]);
    assert_ne!(code, 0);
    assert!(error.contains("not registered"), "{error}");
}
