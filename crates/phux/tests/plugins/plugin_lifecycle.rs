use tempfile::TempDir;

fn run_with_xdg(args: &[&str], xdg: &std::path::Path) -> (i32, String, String) {
    let data = xdg.join("data");
    let state = xdg.join("state");
    let runtime = xdg.join("runtime");
    crate::common::phux_in(
        [
            ("XDG_CONFIG_HOME", xdg),
            ("XDG_DATA_HOME", data.as_path()),
            ("XDG_STATE_HOME", state.as_path()),
            ("XDG_RUNTIME_DIR", runtime.as_path()),
        ],
        args,
    )
    .into_parts()
}

/// The stderr build banner, now a plain `phux <version>` line, matched in
/// full so the absence assertions below stay meaningful.
const BANNER_FRAGMENT: &str = concat!("phux ", env!("CARGO_PKG_VERSION"));

fn write_manifest(plugin_dir: &std::path::Path, id: &str) -> std::path::PathBuf {
    std::fs::create_dir_all(plugin_dir).expect("create plugin dir");
    let manifest = plugin_dir.join("phux-plugin.toml");
    std::fs::write(
        &manifest,
        format!(
            r#"
id = "{id}"
name = "Lifecycle"
version = "0.1.0"
min_phux_version = "0.0.2"

[[actions]]
id = "open"
title = "Open"
command = ["true"]

[[events]]
id = "idle"
title = "Pane idle"
on = "pane-exit"
command = ["true"]

[[panes]]
id = "board"
title = "Agent Board"
placement = "split"
command = ["true"]

[[links]]
id = "ticket"
title = "Open ticket"
contexts = ["pane"]
patterns = ["https://linear.app/*"]
command = ["true"]
"#
        ),
    )
    .expect("write manifest");
    manifest
}

#[test]
fn link_list_disable_enable_unlink_json_is_machine_readable() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    let manifest = write_manifest(&tmp.path().join("plugin"), "example.lifecycle");
    let manifest_arg = manifest.to_string_lossy();

    let (code, stdout, stderr) = run_with_xdg(&["plugin", "link", &manifest_arg, "--json"], &xdg);
    assert_eq!(
        code, 0,
        "`plugin link --json` should exit 0; stderr={stderr}"
    );
    assert!(
        !stdout.contains(BANNER_FRAGMENT) && !stderr.contains(BANNER_FRAGMENT),
        "`plugin link --json` must be banner-free; stdout={stdout:?} stderr={stderr:?}"
    );
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("link stdout is JSON");
    assert_eq!(value["plugin"]["id"], "example.lifecycle");
    assert_eq!(value["plugin"]["enabled"], true);
    assert!(xdg.join("phux").join("config.toml").exists());

    let run = |args: &[&str]| -> serde_json::Value {
        let verb = args[1];
        let (code, stdout, stderr) = run_with_xdg(args, &xdg);
        assert_eq!(
            code, 0,
            "`plugin {verb} --json` should exit 0; stderr={stderr}"
        );
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("{verb} stdout is JSON: {e:?}"))
    };
    let value = run(&["plugin", "list", "--json"]);
    assert_eq!(value["plugins"][0]["id"], "example.lifecycle");
    assert_eq!(value["plugins"][0]["events"][0]["id"], "idle");
    assert_eq!(value["plugins"][0]["panes"][0]["id"], "board");
    assert_eq!(value["plugins"][0]["links"][0]["id"], "ticket");

    let value = run(&["plugin", "disable", "example.lifecycle", "--json"]);
    assert_eq!(value["plugin"]["enabled"], false);

    let value = run(&["plugin", "enable", "example.lifecycle", "--json"]);
    assert_eq!(value["plugin"]["enabled"], true);

    let value = run(&["plugin", "unlink", "example.lifecycle", "--json"]);
    assert_eq!(value["removed"]["id"], "example.lifecycle");

    let value = run(&["plugin", "list", "--json"]);
    assert_eq!(value["plugins"].as_array().expect("plugins array").len(), 0);
}

#[test]
fn relative_manifest_entries_survive_toggle() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    let config_dir = xdg.join("phux");
    let plugin_dir = config_dir.join("plugins").join("relative");
    write_manifest(&plugin_dir, "example.relative-lifecycle");
    std::fs::write(
        config_dir.join("config.toml"),
        r#"
[[plugins]]
manifest = "./plugins/relative/phux-plugin.toml"
enabled = true
"#,
    )
    .expect("write config");

    let (code, stdout, stderr) = run_with_xdg(
        &["plugin", "disable", "example.relative-lifecycle", "--json"],
        &xdg,
    );
    assert_eq!(
        code, 0,
        "`plugin disable --json` should exit 0 for relative manifests; stderr={stderr}"
    );
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("disable stdout is JSON");
    assert_eq!(
        value["plugin"]["manifest"],
        "./plugins/relative/phux-plugin.toml"
    );
    assert_eq!(value["plugin"]["enabled"], false);

    let config = std::fs::read_to_string(config_dir.join("config.toml")).expect("read config");
    assert!(config.contains(r#"manifest = "./plugins/relative/phux-plugin.toml""#));
    assert!(config.contains("enabled = false"));
}

#[test]
fn duplicate_registry_plugin_ids_are_rejected() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    let config_dir = xdg.join("phux");
    let first = write_manifest(
        &config_dir.join("plugins").join("first"),
        "example.duplicate",
    );
    let second = write_manifest(
        &config_dir.join("plugins").join("second"),
        "example.duplicate",
    );
    std::fs::write(
        config_dir.join("config.toml"),
        format!(
            r#"
[[plugins]]
manifest = "{}"
enabled = true

[[plugins]]
manifest = "{}"
enabled = true
"#,
            first.display(),
            second.display()
        ),
    )
    .expect("write config");

    let (code, stdout, stderr) = run_with_xdg(&["plugin", "disable", "example.duplicate"], &xdg);

    assert_ne!(code, 0, "duplicate plugin ids should be refused");
    assert!(stdout.is_empty());
    assert!(stderr.contains("duplicate plugin id 'example.duplicate'"));
}

#[test]
fn validate_rejects_an_event_that_names_no_hook_event() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    let manifest = write_manifest(&tmp.path().join("plugin"), "example.dead-event");
    let (code, stdout, stderr) =
        run_with_xdg(&["plugin", "validate", &manifest.to_string_lossy()], &xdg);
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(
        stdout.contains("valid example.dead-event"),
        "stdout={stdout}"
    );
    let text = std::fs::read_to_string(&manifest).expect("read manifest");
    std::fs::write(&manifest, text.replace("\"pane-exit\"", "\"pane-exited\""))
        .expect("write manifest");
    let manifest_arg = manifest.to_string_lossy();

    let (code, stdout, stderr) = run_with_xdg(&["plugin", "validate", &manifest_arg], &xdg);
    assert_ne!(
        code, 0,
        "a dead event must fail validation; stdout={stdout}"
    );
    assert!(
        stderr.contains("event `idle` listens for `pane-exited`, which is not a hook event")
            && stderr.contains("did you mean `pane-exit`?"),
        "stderr={stderr}"
    );

    let (code, stdout, stderr) =
        run_with_xdg(&["plugin", "validate", &manifest_arg, "--json"], &xdg);
    assert_ne!(code, 0);
    assert!(stdout.is_empty(), "stdout={stdout}");
    assert!(stderr.contains("pane-exited"), "stderr={stderr}");

    // Linking still works (the loader is lenient); the registry check fails.
    let (code, _, stderr) = run_with_xdg(&["plugin", "link", &manifest_arg], &xdg);
    assert_eq!(code, 0, "stderr={stderr}");
    let (code, _, stderr) = run_with_xdg(&["plugin", "validate"], &xdg);
    assert_ne!(code, 0);
    assert!(
        stderr.contains("did you mean `pane-exit`?"),
        "stderr={stderr}"
    );
}

#[test]
fn validate_checks_the_ui_table() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    let plugin = tmp.path().join("plugin");
    let manifest = write_manifest(&plugin, "example.board");
    let base = std::fs::read_to_string(&manifest).expect("read manifest");
    std::fs::write(plugin.join("ui.js"), "module.exports = {};").expect("write entry");
    let manifest_arg = manifest.to_string_lossy().into_owned();
    let with_ui = |table: &str| {
        std::fs::write(&manifest, format!("{base}\n[ui]\n{table}\n")).expect("write manifest");
        run_with_xdg(&["plugin", "validate", &manifest_arg], &xdg)
    };

    let (code, stdout, stderr) =
        with_ui("entry = \"ui.js\"\ncontract = \"0.1\"\ncapabilities = [\"panes.read\"]");
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(stdout.contains("valid example.board"), "stdout={stdout}");
    let (code, stdout, stderr) =
        run_with_xdg(&["plugin", "validate", &manifest_arg, "--json"], &xdg);
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(stdout.contains("\"capabilities\""), "stdout={stdout}");

    let (code, stdout, stderr) = with_ui("entry = \"ui.js\"\ncontract = \"0.9\"");
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(
        stdout.contains("[ui] contract 0.9 is newer"),
        "stdout={stdout}"
    );

    for (table, why) in [
        (
            "entry = \"missing.js\"\ncontract = \"0.1\"",
            "does not exist",
        ),
        (
            "entry = \"../ui.js\"\ncontract = \"0.1\"",
            "relative path under the plugin root",
        ),
        ("entry = \"ui.js\"\ncontract = \"1.0\"", "is not supported"),
        (
            "entry = \"ui.js\"\ncontract = \"0.1\"\ncapabilities = [\"fs.read\"]",
            "is unknown",
        ),
        ("entry = \"ui.js\"", "missing field `contract`"),
    ] {
        let (code, _, stderr) = with_ui(table);
        assert_ne!(code, 0, "{table}");
        assert!(stderr.contains(why), "{table}: stderr={stderr}");
    }
}

/// The plugin UI docs' worked example validates as shipped.
#[test]
fn validate_accepts_the_agent_board_example() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    // Read at run time: a compiled-in checkout path defeats the build cache.
    let root = std::env::var("CARGO_MANIFEST_DIR").expect("cargo test sets CARGO_MANIFEST_DIR");
    let example = std::path::Path::new(&root)
        .join("../../examples/plugins/agent-board")
        .canonicalize()
        .expect("the agent board example");
    let example = example.to_string_lossy();
    let (code, stdout, stderr) = run_with_xdg(&["plugin", "validate", &example], &xdg);
    assert_eq!(code, 0, "stderr={stderr}");
    assert!(
        stdout.contains("valid com.phux.demo.agent-board"),
        "stdout={stdout}"
    );
    assert!(!stdout.contains("is newer"), "stdout={stdout}");
}

#[test]
#[cfg(unix)]
fn lifecycle_refuses_to_overwrite_symlinked_config() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    let config_dir = xdg.join("phux");
    std::fs::create_dir_all(&config_dir).expect("create config dir");
    let victim = tmp.path().join("victim.toml");
    std::fs::write(&victim, "do-not-touch").expect("write victim");
    std::os::unix::fs::symlink(&victim, config_dir.join("config.toml")).expect("symlink config");
    let manifest = write_manifest(&tmp.path().join("plugin"), "example.symlink");
    let manifest_arg = manifest.to_string_lossy();

    let (code, stdout, stderr) = run_with_xdg(&["plugin", "link", &manifest_arg, "--json"], &xdg);

    assert_ne!(code, 0, "symlinked config should be refused");
    assert!(stdout.is_empty());
    assert!(stderr.contains("must not be a symlink"));
    assert_eq!(
        std::fs::read_to_string(victim).expect("read victim"),
        "do-not-touch"
    );
}

#[test]
fn link_toggle_and_unlink_work_with_inline_plugins_array() {
    let tmp = TempDir::new().expect("tempdir");
    let xdg = tmp.path().join("xdg");
    let config_dir = xdg.join("phux");
    let first = write_manifest(&tmp.path().join("first"), "example.inline-first");
    let second = write_manifest(&tmp.path().join("second"), "example.inline-second");
    std::fs::create_dir_all(&config_dir).expect("create config dir");
    std::fs::write(
        config_dir.join("config.toml"),
        format!("plugins = [ {{ manifest = \"{}\" }} ]\n", first.display()),
    )
    .expect("seed inline plugins");

    let run_ok = |args: &[&str]| -> serde_json::Value {
        let (code, stdout, stderr) = run_with_xdg(args, &xdg);
        assert_eq!(code, 0, "args={args:?} stderr={stderr}");
        serde_json::from_str(&stdout).unwrap_or_else(|e| panic!("JSON for {args:?}: {e:?}"))
    };

    let second_arg = second.to_string_lossy();
    let linked = run_ok(&["plugin", "link", &second_arg, "--json"]);
    assert_eq!(linked["plugin"]["id"], "example.inline-second");
    assert_eq!(linked["plugin"]["enabled"], true);

    let (check_code, _, check_stderr) = run_with_xdg(&["config", "check"], &xdg);
    assert_eq!(
        check_code, 0,
        "`config check` must accept updated inline array: {check_stderr}"
    );

    // Re-linking an existing inline entry updates it in place rather than duplicating it.
    let first_arg = first.to_string_lossy();
    let relinked = run_ok(&["plugin", "link", &first_arg, "--disabled", "--json"]);
    assert_eq!(relinked["plugin"]["id"], "example.inline-first");
    assert_eq!(relinked["plugin"]["enabled"], false);

    let listed = run_ok(&["plugin", "list", "--json"]);
    let plugins = listed["plugins"].as_array().expect("plugins array");
    assert_eq!(plugins.len(), 2);
    assert_eq!(plugins[0]["id"], "example.inline-first");
    assert_eq!(plugins[0]["enabled"], false);
    assert_eq!(plugins[1]["id"], "example.inline-second");
    assert_eq!(plugins[1]["enabled"], true);

    let enabled = run_ok(&["plugin", "enable", "example.inline-first", "--json"]);
    assert_eq!(enabled["plugin"]["enabled"], true);

    let removed = run_ok(&["plugin", "unlink", "example.inline-first", "--json"]);
    assert_eq!(removed["removed"]["id"], "example.inline-first");

    let listed = run_ok(&["plugin", "list", "--json"]);
    let plugins = listed["plugins"].as_array().expect("plugins array");
    assert_eq!(plugins.len(), 1);
    assert_eq!(plugins[0]["id"], "example.inline-second");
}
