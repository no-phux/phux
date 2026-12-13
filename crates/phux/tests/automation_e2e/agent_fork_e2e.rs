//! `phux agent fork`: the fork runs the template's `fork_args` with the
//! stored session id beside the original, which keeps running, or in a new
//! tab when the original is not in the shown layout; with `fresh_args` the
//! fork gets its own id and resume record; an agent without `fork_args` is
//! refused and no pane appears.

use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::common;

const TEMPLATE: &str = r#"schema_version = 1
id = "@id@"
kind = "terminal-agent"

[session_identity]
mode = "native-or-phux"
native_env = "PHUX_FAKE_SESSION_ID"
restore = "external-cli"
resume_args = ["--resume", "${PHUX_AGENT_SESSION_ID}"]
@fork@
[launch]
command = ["${PHUX_PLUGIN_ROOT}/fake-agent.sh"]
working_directory = "workspace"
"#;

/// `XDG_CONFIG_HOME` enabling a plugin with `forking` (declares
/// `fork_args`) and `plain` (does not), both running one fake agent.
fn write_plugin(root: &Path) -> PathBuf {
    let plugin = root.join("plugin");
    let xdg = root.join("xdg");
    for dir in [plugin.join("integrations"), xdg.join("phux")] {
        std::fs::create_dir_all(dir).expect("fixture dirs");
    }
    let manifest = plugin.join("phux-plugin.toml");
    std::fs::write(
        &manifest,
        "id = \"test.fork\"\nname = \"Fork test\"\nversion = \"1.0.0\"\nmin_phux_version = \"0.0.2\"\n",
    )
    .expect("manifest");
    for (id, fork) in [
        (
            "forking",
            r#"fork_args = ["--fork", "${PHUX_AGENT_SESSION_ID}"]
fresh_args = ["--session-id", "${PHUX_AGENT_SESSION_ID}"]"#,
        ),
        ("plain", ""),
    ] {
        let template = TEMPLATE.replace("@id@", id).replace("@fork@", fork);
        std::fs::write(plugin.join(format!("integrations/{id}.toml")), template).expect("template");
    }
    common::write_executable(
        plugin.join("fake-agent.sh"),
        "#!/bin/sh\nprintf 'FAKE_AGENT_ARGS=%s\\n' \"$*\"\nprintf 'FAKE_AGENT_CWD=%s\\n' \"$PWD\"\nexec sleep 600\n",
    );
    std::fs::write(
        xdg.join("phux/config.toml"),
        format!(
            "[[plugins]]\nmanifest = {:?}\nenabled = true\n",
            manifest.display().to_string()
        ),
    )
    .expect("config");
    xdg
}

fn phux(server: &common::ServerGuard, xdg: &Path, args: &[&str]) -> common::Out {
    let mut cmd = server.cmd_global(args);
    cmd.env("XDG_CONFIG_HOME", xdg)
        .env("PHUX_FAKE_SESSION_ID", "thread-42");
    common::Out::of(&mut cmd)
}

/// Wait for `marker` on `pane`'s screen.
fn painted(server: &common::ServerGuard, xdg: &Path, pane: &str, marker: &str) {
    let out = phux(
        server,
        xdg,
        &["wait", "--until", marker, "--timeout", "60", pane],
    );
    assert!(out.success(), "{pane} never showed {marker:?}: {out:?}");
}

fn terminals(server: &common::ServerGuard, xdg: &Path) -> Vec<Value> {
    let listing = phux(server, xdg, &["ls", "--json"]).json();
    listing["resources"].as_array().expect("resources").clone()
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_fork_starts_beside_the_original_and_an_unforkable_agent_is_refused() {
    let root = tempfile::tempdir().expect("temp root");
    let xdg = write_plugin(root.path());
    let work = root.path().canonicalize().expect("canonical root");
    let work = work.to_str().expect("UTF-8");
    let server = common::ServerGuard::builder("fork")
        .seed_command("exec sleep 600")
        .start();
    let launch = |id: &str| {
        let out = phux(
            &server,
            &xdg,
            &["launch", id, "-c", work, "--target", "@1", "--json"],
        )
        .json();
        format!("@{}", out["terminal_id"])
    };

    let original = launch("forking");
    painted(
        &server,
        &xdg,
        &original,
        "FAKE_AGENT_ARGS=--resume thread-42",
    );
    let forked = phux(&server, &xdg, &["agent", "fork", &original, "--json"]).json();
    let fork = format!("@{}", forked["terminal_id"]);
    assert_eq!(forked["parent"], original.as_str(), "{forked}");
    painted(&server, &xdg, &fork, "FAKE_AGENT_ARGS=--fork thread-42");
    painted(&server, &xdg, &fork, &format!("FAKE_AGENT_CWD={work}"));
    // The fork runs under an id phux minted and stamped on its pane, so
    // forking the fork (or resuming it after a restart) names that id, not
    // the original's.
    let argv = forked["argv"].as_array().expect("argv");
    let own = argv.last().and_then(Value::as_str).expect("the fork's id");
    assert_eq!(argv[argv.len() - 2], "--session-id", "{forked}");
    assert_ne!(own, "thread-42");
    let refork = phux(&server, &xdg, &["agent", "fork", &fork, "--tab", "--json"]).json();
    painted(
        &server,
        &xdg,
        &format!("@{}", refork["terminal_id"]),
        &format!("FAKE_AGENT_ARGS=--fork {own} --session-id"),
    );
    let listed = terminals(&server, &xdg);
    let entry = |pane: &str| listed.iter().find(|r| r["id"] == pane).cloned();
    assert_eq!(
        entry(&fork).expect("fork listed")["parent"],
        original.as_str()
    );
    assert!(entry(&original).is_some(), "the original keeps running");
    let screen = phux(&server, &xdg, &["snapshot", &original]);
    assert!(
        screen.stdout.contains("FAKE_AGENT_ARGS=--resume thread-42"),
        "the original is untouched: {screen:?}"
    );

    let tabbed = phux(
        &server,
        &xdg,
        &["agent", "fork", &original, "--tab", "--json"],
    )
    .json();
    painted(
        &server,
        &xdg,
        &format!("@{}", tabbed["terminal_id"]),
        "FAKE_AGENT_ARGS=--fork thread-42",
    );

    assert_eq!(forked["placement"], "split", "{forked}");
    assert_eq!(tabbed["placement"], "tab", "{tabbed}");

    // Launched without `--target`, the pane is not in the shown layout, so
    // it cannot be split; the fork opens in a new tab instead.
    let hidden = phux(&server, &xdg, &["launch", "forking", "-c", work, "--json"]).json();
    let hidden = format!("@{}", hidden["terminal_id"]);
    painted(&server, &xdg, &hidden, "FAKE_AGENT_ARGS=--resume thread-42");
    let split = phux(&server, &xdg, &["spawn", "--target", &hidden, "--json"]);
    assert_eq!(split.code, 1, "the pane is not a split leaf: {split:?}");
    let before = terminals(&server, &xdg).len();
    let fell_back = phux(&server, &xdg, &["agent", "fork", &hidden, "--json"]).json();
    assert_eq!(fell_back["placement"], "tab", "{fell_back}");
    assert_eq!(fell_back["parent"], hidden.as_str(), "{fell_back}");
    painted(
        &server,
        &xdg,
        &format!("@{}", fell_back["terminal_id"]),
        "FAKE_AGENT_ARGS=--fork thread-42",
    );
    assert_eq!(
        terminals(&server, &xdg).len(),
        before + 1,
        "the refused split started nothing"
    );

    let plain = launch("plain");
    painted(&server, &xdg, &plain, "FAKE_AGENT_ARGS=--resume thread-42");
    let before = terminals(&server, &xdg).len();
    let refused = phux(&server, &xdg, &["agent", "fork", &plain, "--json"]);
    assert_eq!(refused.code, 2, "{refused:?}");
    assert_eq!(refused.json_error()["error"]["code"], "fork_unsupported");
    assert_eq!(
        terminals(&server, &xdg).len(),
        before,
        "no pane for a refusal"
    );
}
