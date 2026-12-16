//! Regressions for the independent package/state review findings.
use crate::support::{TestHome, repo_root, write_fixture_plugin};
use std::path::Path;
use std::process::Command;

fn install(home: &TestHome, source: &Path) {
    let (code, _, err) = home.run(&["plugin", "install", source.to_str().unwrap()]);
    assert_eq!(code, 0, "{err}");
}

#[test]
fn incomplete_v2_evidence_never_adopts_differing_legacy_content() {
    let home = TestHome::new();
    let source = home.scratch.join("source");
    let id = "example.broken-lock";
    write_fixture_plugin(&source, id, "0.1.0", "0.0.1", "");
    install(&home, &source);
    let complete = std::fs::read_to_string(home.lockfile()).unwrap();
    let config = std::fs::read(home.config_toml()).unwrap();
    let legacy = home.plugins_dir().join(id);
    write_fixture_plugin(&legacy, id, "9.9.9", "0.0.1", "");
    std::fs::write(legacy.join("operator-data"), "preserve").unwrap();
    for removed in [
        vec!["directory"],
        vec!["content_digest"],
        vec!["directory", "content_digest"],
        vec!["directory", "content_digest", "source_digest"],
    ] {
        let mut doc: toml_edit::DocumentMut = complete.parse().unwrap();
        let table = doc["plugin"][0].as_table_mut().unwrap();
        for field in removed {
            table.remove(field);
        }
        let broken = doc.to_string();
        std::fs::write(home.lockfile(), &broken).unwrap();
        let (code, _, err) = home.run(&["plugin", "restore", id]);
        assert_ne!(code, 0, "{err}");
        assert!(
            err.contains("incomplete immutable revision identity"),
            "{err}"
        );
        assert_eq!(std::fs::read_to_string(home.lockfile()).unwrap(), broken);
        assert_eq!(std::fs::read(home.config_toml()).unwrap(), config);
        assert_eq!(
            std::fs::read_to_string(legacy.join("operator-data")).unwrap(),
            "preserve"
        );
    }
}

#[cfg(unix)]
#[test]
fn unreadable_legacy_and_destination_files_fail_migration_without_equality_or_publication() {
    use std::os::unix::fs::PermissionsExt as _;
    let uid = Command::new("id").arg("-u").output().unwrap();
    if uid.stdout == b"0\n" {
        return;
    } // Root bypasses file mode bits; local non-root gate covers this.
    let home = TestHome::new();
    let source = home.scratch.join("source");
    let id = "com.phux.demo.continuum";
    write_fixture_plugin(&source, id, "0.1.0", "0.0.1", "");
    install(&home, &source);
    let old = home.installed_dir(id);
    let legacy = old.join("state/archive");
    let destination = home.plugin_state(id).join("archive");
    std::fs::create_dir_all(legacy.parent().unwrap()).unwrap();
    std::fs::create_dir_all(destination.parent().unwrap()).unwrap();
    std::fs::write(&legacy, "left").unwrap();
    std::fs::write(&destination, "else").unwrap();
    std::fs::set_permissions(&legacy, std::fs::Permissions::from_mode(0o0)).unwrap();
    std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o0)).unwrap();
    let lock = std::fs::read(home.lockfile()).unwrap();
    let config = std::fs::read(home.config_toml()).unwrap();
    write_fixture_plugin(&source, id, "0.2.0", "0.0.1", "");
    let (code, _, err) = home.run(&["plugin", "update", id]);
    std::fs::set_permissions(&legacy, std::fs::Permissions::from_mode(0o600)).unwrap();
    std::fs::set_permissions(&destination, std::fs::Permissions::from_mode(0o600)).unwrap();
    assert_ne!(code, 0);
    assert!(
        err.contains("could not read") && err.contains("archive"),
        "{err}"
    );
    assert_eq!(std::fs::read_to_string(legacy).unwrap(), "left");
    assert_eq!(std::fs::read_to_string(destination).unwrap(), "else");
    assert_eq!(std::fs::read(home.lockfile()).unwrap(), lock);
    assert_eq!(std::fs::read(home.config_toml()).unwrap(), config);
}

#[test]
fn mixed_v1_upgrade_marks_remaining_legacy_entries_explicitly() {
    let home = TestHome::new();
    for id in ["example.one", "example.two"] {
        write_fixture_plugin(&home.plugins_dir().join(id), id, "0.1.0", "0.0.1", "");
    }
    std::fs::write(home.lockfile(), "version = 1\n[[plugin]]\nid = 'example.one'\nsource = 'dir'\nref = '/offline/one'\n[[plugin]]\nid = 'example.two'\nsource = 'dir'\nref = '/offline/two'\n").unwrap();
    for id in ["example.one", "example.two"] {
        let (code, _, err) = home.run(&["plugin", "restore", id]);
        assert_eq!(code, 0, "{err}");
        assert!(home.installed_dir(id).join("payload.txt").is_file());
        if id == "example.one" {
            assert!(
                std::fs::read_to_string(home.lockfile())
                    .unwrap()
                    .contains("legacy_snapshot = true")
            );
        }
    }
    assert!(
        !std::fs::read_to_string(home.lockfile())
            .unwrap()
            .contains("legacy_snapshot")
    );
}

#[test]
fn ambiguous_v1_sanitized_directory_cannot_replace_another_plugins_config() {
    let home = TestHome::new();
    let legacy = home.plugins_dir().join("example-a");
    write_fixture_plugin(&legacy, "example-a", "0.1.0", "0.0.1", "");
    let source = home.scratch.join("source");
    write_fixture_plugin(&source, "example:a", "0.2.0", "0.0.1", "");
    std::fs::create_dir_all(home.config_toml().parent().unwrap()).unwrap();
    let config = format!(
        "[[plugins]]\nmanifest = '{}'\n",
        legacy.join("phux-plugin.toml").display()
    );
    std::fs::write(home.config_toml(), &config).unwrap();
    let lock = format!(
        "version = 1\n[[plugin]]\nid = 'example:a'\nsource = 'dir'\nref = '{}'\n",
        source.display()
    );
    std::fs::write(home.lockfile(), &lock).unwrap();
    let (code, _, err) = home.run(&["plugin", "update", "example:a"]);
    assert_ne!(code, 0);
    assert!(err.contains("previous package identity conflict"), "{err}");
    assert_eq!(std::fs::read_to_string(home.config_toml()).unwrap(), config);
    assert_eq!(std::fs::read_to_string(home.lockfile()).unwrap(), lock);
}

#[test]
fn headless_stdio_json_is_structured_unsupported_and_never_runs_the_child() {
    let home = TestHome::new();
    let source = home.scratch.join("source");
    let id = "example.stdio-refusal";
    write_fixture_plugin(&source, id, "0.1.0", "0.0.1", "");
    let manifest = source.join("phux-plugin.toml");
    let text = std::fs::read_to_string(&manifest).unwrap().replace(
        "command = [\"true\"]",
        "command = [\"sh\", \"-c\", \"touch should-not-run\"]\nprotocol = \"stdio-v1\"",
    );
    std::fs::write(manifest, text).unwrap();
    install(&home, &source);
    let (code, stdout, stderr) = home.run(&["config", "run", id, "open", "--json"]);
    assert_ne!(code, 0);
    assert!(stdout.is_empty());
    let error: serde_json::Value = serde_json::from_str(stderr.trim()).unwrap();
    assert_eq!(error["schema_version"], 1);
    assert_eq!(error["error"]["code"], "format_unsupported");
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("stdio-v1")
    );
    assert!(!home.installed_dir(id).join("should-not-run").exists());
}

fn copy_package(source: &Path, target: &Path) {
    std::fs::create_dir_all(target).unwrap();
    for entry in std::fs::read_dir(source).unwrap() {
        let entry = entry.unwrap();
        let destination = target.join(entry.file_name());
        if entry.file_type().unwrap().is_dir() {
            copy_package(&entry.path(), &destination);
        } else {
            std::fs::copy(entry.path(), destination).unwrap();
        }
    }
}
fn change_version(source: &Path) {
    let path = source.join("phux-plugin.toml");
    let mut doc: toml_edit::DocumentMut = std::fs::read_to_string(&path).unwrap().parse().unwrap();
    doc["version"] = toml_edit::value("0.2.0");
    std::fs::write(path, doc.to_string()).unwrap();
}
fn run_script(root: &Path, script: &str, state: &Path, stub: &Path) -> std::process::Output {
    Command::new("sh")
        .arg(root.join("scripts").join(script))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("PHUX_PLUGIN_ROOT", root)
        .env("PHUX_PLUGIN_STATE", state)
        .env("PHUX_BIN", stub)
        .output()
        .unwrap()
}

#[test]
fn installed_continuum_saves_updates_and_restores_from_external_state() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = TestHome::new();
    let source = home.scratch.join("external-continuum");
    copy_package(&repo_root().join("plugins/continuum"), &source);
    install(&home, &source);
    let id = "com.phux.demo.continuum";
    let old = home.installed_dir(id);
    let stub = home.scratch.join("phux-stub");
    std::fs::write(&stub, "#!/bin/sh\nif [ \"$1\" = archive ] && [ \"$2\" = import ]; then cat \"$3\"; exit; fi\nwhile [ $# -gt 0 ]; do\n if [ \"$1\" = --output ]; then printf saved-archive > \"$2\"; exit; fi\n shift\ndone\nexit 1\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o700)).unwrap();
    let state = home.plugin_state(id);
    let saved = run_script(&old, "autosave.sh", &state, &stub);
    assert!(
        saved.status.success(),
        "{}",
        String::from_utf8_lossy(&saved.stderr)
    );
    change_version(&source);
    let (code, _, err) = home.run(&["plugin", "update", id]);
    assert_eq!(code, 0, "{err}");
    let current = home.installed_dir(id);
    assert_ne!(old, current);
    let restored = run_script(&current, "restore-latest.sh", &state, &stub);
    assert!(restored.status.success());
    assert_eq!(restored.stdout, b"saved-archive");
    assert!(!old.join("state").exists());
    assert!(!current.join("state").exists());
    assert_eq!(
        home.run(&["plugin", "restore", id]).0,
        0,
        "normal script writes must not invalidate package digest"
    );
}

fn direct_script(home: &TestHome, root: &Path, script: &str) -> Command {
    let mut command = Command::new("sh");
    command
        .arg(root.join("scripts").join(script))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("TMPDIR", std::env::temp_dir())
        .env("HOME", &home.scratch)
        .env("XDG_CONFIG_HOME", &home.xdg_config)
        .env("XDG_DATA_HOME", &home.xdg_data)
        .env("XDG_STATE_HOME", home.scratch.join("state"))
        .env("PHUX_PROFILE", "default")
        .env("PHUX_PLUGIN_ROOT", root)
        .env("PHUX_BIN", crate::runner::phux_bin());
    command
}

#[test]
fn direct_managed_agent_and_bench_scripts_resolve_external_state_without_runtime_env() {
    direct_agent_case(false);
}
#[test]
fn direct_agent_and_bench_scripts_resolve_canonical_symlink_store() {
    direct_agent_case(true);
}
fn alias_store(home: &TestHome) {
    let physical = home.scratch.join("extension-store");
    std::fs::create_dir_all(&physical).unwrap();
    std::fs::create_dir_all(home.plugins_dir().parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(physical, home.plugins_dir()).unwrap();
}
fn direct_agent_case(alias: bool) {
    let home = TestHome::new();
    if alias {
        alias_store(&home);
    }
    let source = home.scratch.join("external-agent-tools");
    copy_package(&repo_root().join("plugins/agent-tools"), &source);
    install(&home, &source);
    let id = "com.phux.demo.agent-tools";
    let root = home.installed_dir(id).canonicalize().unwrap();
    for script in ["link-integration.sh", "list-bench.sh"] {
        let failed = direct_script(&home, &root, script)
            .env("PHUX_BIN", "/missing/resolver")
            .arg("codex")
            .output()
            .unwrap();
        assert!(
            !failed.status.success(),
            "unknown ownership must not fall back into code"
        );
    }
    let result = direct_script(&home, &root, "link-integration.sh")
        .arg("codex")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let state = home.plugin_state(id);
    assert!(state.join("integrations/codex.link").is_file());
    assert!(!root.join("state").exists());
    std::fs::write(state.join("agent-bench.tsv"), "stable bench\n").unwrap();
    let result = direct_script(&home, &root, "list-bench.sh")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(result.stdout, b"stable bench\n");
    let explicit = home.scratch.join("explicit-links");
    let result = direct_script(&home, &root, "link-integration.sh")
        .env("PHUX_BIN", "/missing/resolver")
        .env("AGENT_TOOLS_STATE_DIR", &explicit)
        .arg("claude-code")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "explicit override cannot require the resolver"
    );
    assert!(explicit.join("claude-code.link").exists());
    let explicit_bench = home.scratch.join("explicit-bench.tsv");
    std::fs::write(&explicit_bench, "explicit bench\n").unwrap();
    let result = direct_script(&home, &root, "list-bench.sh")
        .env("PHUX_BIN", "/missing/resolver")
        .env("AGENT_BENCH_STATE", &explicit_bench)
        .output()
        .unwrap();
    assert!(result.status.success());
    assert_eq!(result.stdout, b"explicit bench\n");
    // Ownership/default choice now requires the canonical CLI; the unmanaged
    // default remains package-local, while explicit overrides need no resolver.
    let result = direct_script(&home, &source, "link-integration.sh")
        .arg("codex")
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "unmanaged checkout must keep direct legacy compatibility"
    );
    assert!(source.join("state/integrations/codex.link").is_file());
    assert_eq!(home.run(&["plugin", "restore", id]).0, 0);
}

#[test]
fn direct_managed_continuum_uses_canonical_resolver_without_runtime_state() {
    direct_continuum_case(false);
}
#[test]
fn direct_continuum_scripts_resolve_canonical_symlink_store() {
    direct_continuum_case(true);
}
fn direct_continuum_case(alias: bool) {
    use std::os::unix::fs::PermissionsExt as _;
    let home = TestHome::new();
    if alias {
        alias_store(&home);
    }
    let source = home.scratch.join("external-continuum");
    copy_package(&repo_root().join("plugins/continuum"), &source);
    install(&home, &source);
    let id = "com.phux.demo.continuum";
    let root = home.installed_dir(id).canonicalize().unwrap();
    let stub = home.scratch.join("phux-stub");
    std::fs::write(&stub, "#!/bin/sh\nif [ \"$1\" = plugin ]; then exec \"$REAL_PHUX\" \"$@\"; fi\nif [ \"$1\" = archive ] && [ \"$2\" = import ]; then cat \"$3\"; exit; fi\nwhile [ $# -gt 0 ]; do\n if [ \"$1\" = --output ]; then printf direct-archive > \"$2\"; exit; fi\n shift\ndone\nexit 1\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o700)).unwrap();
    for script in ["autosave.sh", "restore-latest.sh"] {
        let failed = direct_script(&home, &root, script)
            .env("PHUX_BIN", &stub)
            .env("REAL_PHUX", "/missing/resolver")
            .output()
            .unwrap();
        assert!(
            !failed.status.success(),
            "failed ownership resolver cannot choose code-local state"
        );
        let result = direct_script(&home, &root, script)
            .env("PHUX_BIN", &stub)
            .env("REAL_PHUX", crate::runner::phux_bin())
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    assert_eq!(
        std::fs::read_to_string(home.plugin_state(id).join("default.json")).unwrap(),
        "direct-archive"
    );
    assert!(!root.join("state").exists());
    for variable in ["CONTINUUM_ARCHIVE", "CONTINUUM_DIR"] {
        let explicit = home.scratch.join(variable);
        let result = direct_script(&home, &root, "autosave.sh")
            .env("PHUX_BIN", &stub)
            .env("REAL_PHUX", "/missing/resolver")
            .env(variable, &explicit)
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "explicit {variable} must not require the resolver"
        );
    }
    let (code, output, err) = home.run(&["plugin", "state-path", root.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{err}");
    let output: serde_json::Value = serde_json::from_str(&output).unwrap();
    assert_eq!(
        std::path::Path::new(output["state_path"].as_str().unwrap()),
        home.plugin_state(id)
    );
    assert_eq!(home.run(&["plugin", "restore", id]).0, 0);
}

#[test]
fn installed_agent_tools_actions_keep_links_across_update_without_package_writes() {
    let home = TestHome::new();
    let source = home.scratch.join("external-agent-tools");
    copy_package(&repo_root().join("plugins/agent-tools"), &source);
    install(&home, &source);
    let id = "com.phux.demo.agent-tools";
    let old = home.installed_dir(id);
    let (code, _, err) = home.run(&["config", "run", id, "link-integration"]);
    assert_eq!(code, 0, "{err}");
    let linked = home.plugin_state(id).join("integrations/codex.link");
    let bytes = std::fs::read(&linked).unwrap();
    change_version(&source);
    assert_eq!(home.run(&["plugin", "update", id]).0, 0);
    assert_ne!(old, home.installed_dir(id));
    assert_eq!(std::fs::read(linked).unwrap(), bytes);
    assert!(!home.installed_dir(id).join("state").exists());
    assert_eq!(home.run(&["plugin", "restore", id]).0, 0);
}
