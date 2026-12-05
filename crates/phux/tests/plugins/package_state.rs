//! First-party scripts consume the exact runtime-provided state directory;
//! explicit legacy overrides win, including per-sidecar directories.
use crate::support::{TestHome, repo_root, write_fixture_plugin};
use std::path::Path;
use std::process::Command;

fn shell(home: &TestHome, relative: &str, state: &Path) -> Command {
    let mut cmd = Command::new("sh");
    cmd.env_clear()
        .env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin")
        .env("HOME", &home.scratch)
        .env(
            "PHUX_PLUGIN_ROOT",
            repo_root()
                .join("plugins")
                .join(relative.split('/').next().unwrap()),
        )
        .env("PHUX_PLUGIN_STATE", state)
        .arg(repo_root().join("plugins").join(relative));
    cmd
}

#[test]
fn integration_and_bench_defaults_use_runtime_state_and_honor_overrides() {
    let home = TestHome::new();
    let state = home.scratch.join("plugin-startup/plugin/sidecar");
    let out = shell(&home, "agent-tools/scripts/link-integration.sh", &state)
        .arg("codex")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(state.join("integrations/codex.link").is_file());
    let override_dir = home.scratch.join("explicit-integrations");
    let out = shell(&home, "agent-tools/scripts/link-integration.sh", &state)
        .env("AGENT_TOOLS_STATE_DIR", &override_dir)
        .arg("claude-code")
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(override_dir.join("claude-code.link").is_file());
    assert!(!state.join("integrations/claude-code.link").exists());
    std::fs::write(state.join("agent-bench.tsv"), "runtime bench\n").unwrap();
    let out = shell(&home, "agent-tools/scripts/list-bench.sh", &state)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "runtime bench\n");
    let bench_override = home.scratch.join("bench-override");
    std::fs::create_dir(&bench_override).unwrap();
    std::fs::write(bench_override.join("agent-bench.tsv"), "explicit bench\n").unwrap();
    let out = shell(&home, "agent-tools/scripts/list-bench.sh", &state)
        .env("AGENT_BENCH_STATE_DIR", &bench_override)
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "explicit bench\n");
}

#[test]
fn continuum_autosave_restore_and_overrides_use_the_same_sidecar_state() {
    use std::os::unix::fs::PermissionsExt as _;
    let home = TestHome::new();
    let stub = home.scratch.join("phux-stub");
    std::fs::write(&stub, "#!/bin/sh\nwhile [ $# -gt 0 ]; do\n if [ \"$1\" = --output ]; then printf archive > \"$2\"; exit 0; fi\n shift\ndone\nexit 0\n").unwrap();
    std::fs::set_permissions(&stub, std::fs::Permissions::from_mode(0o700)).unwrap();
    let state = home.scratch.join("plugin-startup/plugin/autosave");
    let out = shell(&home, "continuum/scripts/autosave.sh", &state)
        .env("PHUX_BIN", &stub)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        std::fs::read_to_string(state.join("default.json")).unwrap(),
        "archive"
    );
    let out = shell(&home, "continuum/scripts/restore-latest.sh", &state)
        .env("PHUX_BIN", &stub)
        .output()
        .unwrap();
    assert!(out.status.success());
    let explicit = home.scratch.join("explicit");
    let out = shell(&home, "continuum/scripts/autosave.sh", &state)
        .env("PHUX_BIN", &stub)
        .env("CONTINUUM_DIR", &explicit)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(explicit.join("default.json").is_file());
    let archive = home.scratch.join("explicit-archive.json");
    let out = shell(&home, "continuum/scripts/autosave.sh", &state)
        .env("PHUX_BIN", &stub)
        .env("CONTINUUM_ARCHIVE", &archive)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(archive.is_file());
}

#[test]
fn update_migrates_known_legacy_state_without_overwrite_and_retains_source() {
    let home = TestHome::new();
    let source = home.scratch.join("continuum");
    let id = "com.phux.demo.continuum";
    write_fixture_plugin(&source, id, "0.1.0", "0.0.1", "");
    assert_eq!(
        home.run(&["plugin", "install", source.to_str().unwrap()]).0,
        0
    );
    let old = home.installed_dir(id);
    std::fs::create_dir(old.join("state")).unwrap();
    std::fs::write(old.join("state/default.json"), "legacy archive").unwrap();
    write_fixture_plugin(&source, id, "0.2.0", "0.0.1", "");
    let (code, _, err) = home.run(&["plugin", "update", id]);
    assert_eq!(code, 0, "{err}");
    let target = home.plugin_state(id).join("default.json");
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "legacy archive");
    assert_eq!(
        std::fs::read_to_string(old.join("state/default.json")).unwrap(),
        "legacy archive"
    );
    let current = home.installed_dir(id);
    std::fs::create_dir(current.join("state")).unwrap();
    std::fs::write(current.join("state/default.json"), "conflicting legacy").unwrap();
    write_fixture_plugin(&source, id, "0.3.0", "0.0.1", "");
    let before = std::fs::read(home.lockfile()).unwrap();
    let (code, _, err) = home.run(&["plugin", "update", id]);
    assert_ne!(code, 0);
    assert!(err.contains("legacy state conflict"), "{err}");
    assert_eq!(std::fs::read(home.lockfile()).unwrap(), before);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "legacy archive");
    assert_eq!(
        std::fs::read_to_string(current.join("state/default.json")).unwrap(),
        "conflicting legacy"
    );
}

#[test]
fn bundled_version_refresh_migrates_known_state_and_keeps_unknown_files() {
    let home = TestHome::new();
    // The marker denotes a bundled install even when a dev checkout exists.
    let root = home.xdg_data.join("phux");
    let crew = root.join("distros/crew");
    std::fs::create_dir_all(&crew).unwrap();
    std::fs::write(crew.join(".phux-bundled"), "old").unwrap();
    let (code, _, err) = home.run(&["config", "distro", "use", "crew"]);
    assert_eq!(code, 0, "{err}");
    let continuum = root.join("plugins/continuum");
    std::fs::create_dir(continuum.join("state")).unwrap();
    std::fs::write(continuum.join("state/default.json"), "bundled archive").unwrap();
    std::fs::write(continuum.join("unknown-user-file"), "unknown").unwrap();
    std::fs::write(continuum.join(".phux-bundled"), "old").unwrap();
    let (code, _, err) = home.run(&["config", "distro", "use", "crew"]);
    assert_eq!(code, 0, "{err}");
    assert_eq!(
        std::fs::read_to_string(
            home.plugin_state("com.phux.demo.continuum")
                .join("default.json")
        )
        .unwrap(),
        "bundled archive"
    );
    let retained = std::fs::read_dir(root.join("bundled-retained"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.join("unknown-user-file").is_file())
        .unwrap();
    assert_eq!(
        std::fs::read_to_string(retained.join("state/default.json")).unwrap(),
        "bundled archive"
    );
    assert_eq!(
        std::fs::read_to_string(retained.join("unknown-user-file")).unwrap(),
        "unknown"
    );
}
