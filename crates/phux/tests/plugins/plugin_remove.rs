//! A Lua plugin's life from a git URL: install, update, an update the
//! `rex_api` gate refuses, and `remove`, after which `update` no longer
//! fetches it. No test contacts the network.

use std::path::Path;

use crate::support::{TestHome, commit_all, init_repo};

const ID: &str = "example.lua-roundtrip";

fn write_lua_plugin(repo: &Path, version: &str, rex_api: u32, greeting: &str) {
    std::fs::create_dir_all(repo.join("lua")).expect("create lua dir");
    std::fs::write(
        repo.join("phux-plugin.toml"),
        format!(
            r#"id = "{ID}"
name = "Lua round trip"
version = "{version}"
min_phux_version = "0.0.1"
rex_api = {rex_api}

[[actions]]
id = "noop"
title = "No-op"
command = ["true"]
"#
        ),
    )
    .expect("write manifest");
    std::fs::write(
        repo.join("lua").join("hello.lua"),
        format!("print({greeting:?})\n"),
    )
    .expect("write lua");
}

fn json(stdout: &str) -> serde_json::Value {
    serde_json::from_str(stdout).unwrap_or_else(|err| panic!("{err}: {stdout}"))
}

fn lock_names(home: &TestHome, id: &str) -> bool {
    std::fs::read_to_string(home.lockfile()).is_ok_and(|lock| lock.contains(id))
}

fn config_names(home: &TestHome, needle: &str) -> bool {
    std::fs::read_to_string(home.config_toml()).is_ok_and(|config| config.contains(needle))
}

/// `phux plugin ARGS --json` must succeed; its stdout as JSON.
fn ok_json(home: &TestHome, rest: &[&str]) -> serde_json::Value {
    let mut command = vec!["plugin"];
    command.extend_from_slice(rest);
    command.push("--json");
    let (code, stdout, stderr) = home.run(&command);
    assert_eq!(code, 0, "phux {command:?}: {stderr}");
    json(&stdout)
}

fn installed_greeting(home: &TestHome) -> String {
    std::fs::read_to_string(home.installed_dir(ID).join("lua/hello.lua")).unwrap()
}

/// Publish `version` to the repo and update to it.
fn release_and_update(home: &TestHome, repo: &Path, version: &str, greeting: &str) {
    write_lua_plugin(
        repo,
        version,
        phux_config::plugin::CURRENT_REX_API,
        greeting,
    );
    commit_all(repo, version);
    let updated = ok_json(home, &["update", ID]);
    assert_eq!(updated["updated"][0]["version"], version);
}

/// A release that needs a newer Lua API is refused; the installed revision
/// stays the one config and lock select.
fn newer_rex_api_update_is_refused(home: &TestHome, repo: &Path) {
    let newer = phux_config::plugin::CURRENT_REX_API + 1;
    let before = home.installed_dir(ID);
    write_lua_plugin(repo, "0.3.0", newer, "three");
    commit_all(repo, "three");
    let (code, _, stderr) = home.run(&["plugin", "update", ID]);
    assert_ne!(code, 0, "a newer rex_api must fail the update");
    let wanted = format!("needs Lua API revision {newer}");
    assert!(stderr.contains(&wanted), "{stderr}");
    assert_eq!(home.installed_dir(ID), before);
}

fn remove_forgets_the_install(home: &TestHome) {
    let revision = home.installed_dir(ID);
    let removed = ok_json(home, &["remove", ID]);
    assert_eq!(removed["removed"]["id"], ID);
    assert_eq!(removed["removed"]["unlinked"], true);
    assert_eq!(removed["removed"]["uninstalled"], true);
    assert!(!lock_names(home, ID), "remove forgets the install");
    assert!(!config_names(home, "phux-plugin.toml"), "remove unlinks it");
    assert!(revision.is_dir(), "installed revisions stay on disk");
}

#[test]
fn a_lua_plugin_installs_updates_and_removes_from_git() {
    let home = TestHome::new();
    let repo = home.scratch.join("repo");
    write_lua_plugin(&repo, "0.1.0", phux_config::plugin::CURRENT_REX_API, "one");
    let url = init_repo(&repo, "one");

    let installed = ok_json(&home, &["install", &url]);
    assert_eq!(installed["installed"]["version"], "0.1.0");
    assert_eq!(installed_greeting(&home), "print(\"one\")\n");
    assert!(config_names(&home, "phux-plugin.toml"));
    let first = home.installed_dir(ID);

    release_and_update(&home, &repo, "0.2.0", "two");
    assert_ne!(
        home.installed_dir(ID),
        first,
        "an update publishes a new revision"
    );
    assert_eq!(installed_greeting(&home), "print(\"two\")\n");

    newer_rex_api_update_is_refused(&home, &repo);
    remove_forgets_the_install(&home);

    // Nothing left to update: the removed plugin is not fetched again.
    write_lua_plugin(&repo, "0.4.0", phux_config::plugin::CURRENT_REX_API, "four");
    commit_all(&repo, "four");
    let updated = ok_json(&home, &["update"]);
    assert!(!updated.to_string().contains(ID), "{updated}");
    let (code, _, stderr) = home.run(&["plugin", "remove", ID]);
    assert_ne!(code, 0, "a second remove has nothing to remove");
    assert!(
        stderr.contains("plugins.lock records no install"),
        "{stderr}"
    );

    let reinstalled = ok_json(&home, &["install", &url]);
    assert_eq!(reinstalled["installed"]["version"], "0.4.0");
}

/// A plugin `link` registered has no install to forget: `remove` unlinks it.
#[test]
fn remove_unlinks_a_linked_plugin() {
    let home = TestHome::new();
    let dir = home.scratch.join("linked");
    write_lua_plugin(&dir, "0.1.0", phux_config::plugin::CURRENT_REX_API, "x");
    let (code, _, stderr) = home.run(&["plugin", "link", dir.to_str().expect("utf-8")]);
    assert_eq!(code, 0, "link: {stderr}");

    let (code, stdout, stderr) = home.run(&["plugin", "rm", ID, "--json"]);
    assert_eq!(code, 0, "rm: {stderr}");
    let removed = json(&stdout);
    assert_eq!(removed["removed"]["unlinked"], true);
    assert_eq!(removed["removed"]["uninstalled"], false);
    assert!(!config_names(&home, "linked"));
    assert!(
        dir.join("phux-plugin.toml").is_file(),
        "linked code is never touched"
    );
}
