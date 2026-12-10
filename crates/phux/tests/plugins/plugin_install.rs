//! End-to-end coverage for `phux plugin install` / `phux plugin update`
//! and the `min_phux_version` gate they enforce.

use std::process::Command;

use crate::support::{TestHome, write_fixture_plugin};

const BUILD_OK: &str = r#"
[[build]]
command = ["sh", "-c", "echo built > build-out.txt"]
"#;

const BUILD_FAIL: &str = r#"
[[build]]
command = ["sh", "-c", "echo boom >&2; exit 3"]
"#;

#[test]
fn relocated_local_source_can_be_repaired_with_state_kept_outside_the_install() {
    let home = TestHome::new();
    let old = home.scratch.join("old-source");
    let new = home.scratch.join("new-source");
    let id = "example.migrated";
    write_fixture_plugin(&old, id, "0.1.0", "0.0.1", "");
    let (code, _, stderr) = home.run(&["plugin", "install", old.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let installed = home.installed_dir(id);
    std::fs::create_dir(installed.join("state")).unwrap();
    std::fs::write(installed.join("state/operator.json"), "operator archive").unwrap();
    let config = std::fs::read(home.config_toml()).unwrap();
    let backup = home.scratch.join("retained-install");
    let copy = "import shutil,sys; shutil.copytree(sys.argv[1], sys.argv[2], symlinks=True)";
    assert!(
        Command::new("python3")
            .args(["-c", copy])
            .arg(&installed)
            .arg(&backup)
            .status()
            .unwrap()
            .success()
    );
    // The same procedure refuses to merge into an existing destination.
    assert!(
        !Command::new("python3")
            .args(["-c", copy])
            .arg(&installed)
            .arg(&backup)
            .output()
            .unwrap()
            .status
            .success()
    );
    std::fs::rename(&old, &new).unwrap();
    write_fixture_plugin(&new, id, "0.2.0", "0.0.1", "");
    let (code, _, _) = home.run(&["plugin", "update", id, "--json"]);
    assert_ne!(code, 0, "the recorded source must first be repaired");
    let mut lock: toml_edit::DocumentMut = std::fs::read_to_string(home.lockfile())
        .unwrap()
        .parse()
        .unwrap();
    lock["plugin"][0]["ref"] = toml_edit::value(new.to_str().unwrap());
    std::fs::write(home.lockfile(), lock.to_string()).unwrap();
    let (code, _, stderr) = home.run(&["plugin", "update", id, "--json"]);
    assert_eq!(code, 0, "{stderr}");
    assert_eq!(
        std::fs::read_to_string(backup.join("state/operator.json")).unwrap(),
        "operator archive"
    );
    assert_ne!(std::fs::read(home.config_toml()).unwrap(), config);
    assert_eq!(
        std::fs::read_to_string(installed.join("state/operator.json")).unwrap(),
        "operator archive"
    );
    assert_ne!(home.installed_dir(id), installed);
    assert!(installed.join("phux-plugin.toml").is_file());
}

#[test]
fn install_from_local_dir_builds_links_and_locks() {
    let home = TestHome::new();
    let fixture = home.scratch.join("fixture");
    write_fixture_plugin(&fixture, "example.install-dir", "0.1.0", "0.0.1", BUILD_OK);

    let (code, stdout, stderr) = home.run(&[
        "plugin",
        "install",
        fixture.to_str().expect("utf-8 path"),
        "--json",
    ]);

    assert_eq!(code, 0, "install should exit 0; stderr={stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("install stdout is JSON");
    assert_eq!(value["installed"]["id"], "example.install-dir");
    assert_eq!(value["installed"]["source"], "dir");
    assert_eq!(value["installed"]["enabled"], true);
    assert!(value["installed"]["rev"].is_null());

    let installed = home.installed_dir("example.install-dir");
    assert!(installed.join("phux-plugin.toml").is_file());
    assert!(installed.join("payload.txt").is_file());
    assert!(installed.join("build-out.txt").is_file());

    let config = std::fs::read_to_string(home.config_toml()).expect("read config");
    assert!(
        config.contains(installed.to_str().unwrap()),
        "config.toml should link the installed manifest: {config}"
    );

    let lock = std::fs::read_to_string(home.lockfile()).expect("read lockfile");
    assert!(lock.contains(r#"id = "example.install-dir""#), "{lock}");
    assert!(lock.contains(r#"source = "dir""#), "{lock}");

    let (code, stdout, stderr) = home.run(&["plugin", "list", "--json"]);
    assert_eq!(code, 0, "list should exit 0; stderr={stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("list stdout is JSON");
    assert_eq!(value["plugins"][0]["id"], "example.install-dir");
    assert_eq!(value["plugins"][0]["version"], "0.1.0");
}

#[test]
fn install_from_tarball_extracts_and_links() {
    let home = TestHome::new();
    let fixture = home.scratch.join("fixture");
    write_fixture_plugin(&fixture, "example.install-tar", "0.1.0", "0.0.1", "");
    let tarball = home.scratch.join("plugin.tar.gz");
    let status = Command::new("tar")
        .arg("-czf")
        .arg(&tarball)
        .arg("-C")
        .arg(&home.scratch)
        .arg("fixture")
        .status()
        .expect("run tar");
    assert!(status.success(), "tar should create the fixture tarball");

    let (code, stdout, stderr) = home.run(&[
        "plugin",
        "install",
        tarball.to_str().expect("utf-8 path"),
        "--json",
    ]);

    assert_eq!(code, 0, "tarball install should exit 0; stderr={stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("install stdout is JSON");
    assert_eq!(value["installed"]["id"], "example.install-tar");
    assert_eq!(value["installed"]["source"], "tarball");
    assert!(
        home.installed_dir("example.install-tar")
            .join("payload.txt")
            .is_file()
    );
}

/// The `min_phux_version` gate refuses an install whose floor
/// is newer than this phux, naming both versions, and leaves no trace:
/// no managed dir, no lockfile entry, no config link.
#[test]
fn install_rejects_future_min_phux_version() {
    let home = TestHome::new();
    let fixture = home.scratch.join("fixture");
    write_fixture_plugin(&fixture, "example.install-future", "0.1.0", "99.0.0", "");

    let (code, stdout, stderr) = home.run(&[
        "plugin",
        "install",
        fixture.to_str().expect("utf-8 path"),
        "--json",
    ]);

    assert_ne!(code, 0, "future floor must fail the install");
    assert!(stdout.is_empty(), "no JSON on failure: {stdout}");
    assert!(stderr.contains("requires phux >= 99.0.0"), "{stderr}");
    assert!(
        stderr.contains(env!("CARGO_PKG_VERSION")),
        "error must name the running phux version: {stderr}"
    );
    assert!(
        !home.plugins_dir().join("revisions").exists(),
        "invalid manifests never publish code"
    );
    assert!(!home.lockfile().exists());
    let config = std::fs::read_to_string(home.config_toml()).unwrap_or_default();
    assert!(!config.contains("example.install-future"), "{config}");
}

/// The `rex_api` gate refuses a plugin whose Lua needs a newer API revision
/// than this phux runs, names both, and leaves no trace; the current
/// revision installs.
#[test]
fn install_gates_rex_api_on_the_lua_api_revision() {
    let home = TestHome::new();
    let future = home.scratch.join("future");
    let newer = phux_config::plugin::CURRENT_REX_API + 1;
    write_fixture_plugin(
        &future,
        "example.install-rex-future",
        "0.1.0",
        "0.0.1",
        &format!("rex_api = {newer}"),
    );

    let (code, stdout, stderr) = home.run(&[
        "plugin",
        "install",
        future.to_str().expect("utf-8 path"),
        "--json",
    ]);

    assert_ne!(code, 0, "a newer rex_api must fail the install");
    assert!(stdout.is_empty(), "no JSON on failure: {stdout}");
    assert!(
        stderr.contains(&format!("needs Lua API revision {newer}"))
            && stderr.contains(&format!(
                "runs revision {}",
                phux_config::plugin::CURRENT_REX_API
            )),
        "{stderr}"
    );
    assert!(!home.plugins_dir().join("revisions").exists());
    assert!(!home.lockfile().exists());

    let current = home.scratch.join("current");
    write_fixture_plugin(
        &current,
        "example.install-rex-current",
        "0.1.0",
        "0.0.1",
        &format!("rex_api = {}", phux_config::plugin::CURRENT_REX_API),
    );
    let (code, _, stderr) = home.run(&["plugin", "install", current.to_str().expect("utf-8")]);
    assert_eq!(code, 0, "the current rex_api installs: {stderr}");
}

#[test]
fn install_build_failure_surfaces_and_does_not_link() {
    let home = TestHome::new();
    let fixture = home.scratch.join("fixture");
    write_fixture_plugin(
        &fixture,
        "example.install-broken",
        "0.1.0",
        "0.0.1",
        BUILD_FAIL,
    );

    let (code, stdout, stderr) =
        home.run(&["plugin", "install", fixture.to_str().expect("utf-8 path")]);

    assert_ne!(code, 0, "failing build must fail the install");
    assert!(stdout.is_empty(), "no success output: {stdout}");
    assert!(stderr.contains("build step 1"), "{stderr}");
    assert!(stderr.contains("exit code 3"), "{stderr}");
    assert!(
        stderr.contains("boom"),
        "captured stderr surfaces: {stderr}"
    );
    assert!(
        !home.plugins_dir().join("revisions").exists(),
        "failed builds never publish code"
    );
    assert!(!home.lockfile().exists());
    let config = std::fs::read_to_string(home.config_toml()).unwrap_or_default();
    assert!(!config.contains("example.install-broken"), "{config}");
    // No staging debris left behind.
    if let Ok(entries) = std::fs::read_dir(home.plugins_dir()) {
        for entry in entries {
            let name = entry.expect("dir entry").file_name();
            assert!(
                !name.to_string_lossy().starts_with(".staging-"),
                "staging dir {name:?} should have been cleaned up"
            );
        }
    }
}

#[test]
fn update_refetches_from_recorded_source() {
    let home = TestHome::new();
    let fixture = home.scratch.join("fixture");
    write_fixture_plugin(&fixture, "example.install-upd", "0.1.0", "0.0.1", BUILD_OK);
    let (code, _, stderr) = home.run(&["plugin", "install", fixture.to_str().expect("utf-8 path")]);
    assert_eq!(code, 0, "install should exit 0; stderr={stderr}");

    // The upstream source moves forward.
    write_fixture_plugin(&fixture, "example.install-upd", "0.2.0", "0.0.1", BUILD_OK);

    let (code, stdout, stderr) = home.run(&["plugin", "update", "example.install-upd", "--json"]);

    assert_eq!(code, 0, "update should exit 0; stderr={stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("update stdout is JSON");
    assert_eq!(value["updated"][0]["id"], "example.install-upd");
    assert_eq!(value["updated"][0]["version"], "0.2.0");

    let (code, stdout, stderr) = home.run(&["plugin", "list", "--json"]);
    assert_eq!(code, 0, "list should exit 0; stderr={stderr}");
    let value: serde_json::Value = serde_json::from_str(&stdout).expect("list stdout is JSON");
    assert_eq!(value["plugins"][0]["version"], "0.2.0");
}

#[test]
fn reinstall_is_refused_in_favor_of_update() {
    let home = TestHome::new();
    let fixture = home.scratch.join("fixture");
    write_fixture_plugin(&fixture, "example.install-twice", "0.1.0", "0.0.1", "");
    let (code, _, stderr) = home.run(&["plugin", "install", fixture.to_str().expect("utf-8 path")]);
    assert_eq!(code, 0, "first install should exit 0; stderr={stderr}");

    let (code, stdout, stderr) =
        home.run(&["plugin", "install", fixture.to_str().expect("utf-8 path")]);

    assert_ne!(code, 0, "second install must be refused");
    assert!(stdout.is_empty());
    assert!(stderr.contains("already installed"), "{stderr}");
    assert!(
        stderr.contains("phux plugin update example.install-twice"),
        "{stderr}"
    );
}
