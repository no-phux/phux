//! Child panes (`phux.parent/v1`): `phux spawn --parent`, and by default
//! the pane the spawn runs in, records the parent; `phux ls --json` lists it,
//! and it outlives the parent's exit.

use crate::common;

use serde_json::Value;

fn json(server: &common::ServerGuard, args: &[&str]) -> Value {
    common::Out::of(&mut server.cmd_global(args)).json()
}

/// `phux spawn` from outside every pane, or by the shell of `pane`.
fn spawn(server: &common::ServerGuard, pane: Option<&common::InPane>, flags: &[&str]) -> String {
    let args = [&["spawn", "--json"], flags, &["--", "sleep", "600"]].concat();
    let doc = pane.map_or_else(|| json(server, &args), |pane| pane.phux(&args).json());
    format!("@{}", doc["terminal_id"])
}

fn parent_of(server: &common::ServerGuard, pane: &str) -> Value {
    let listing = json(server, &["ls", "--json"]);
    let resources = listing["resources"].as_array().expect("resources");
    (resources.iter())
        .find(|r| r["id"] == pane)
        .map(|r| r["parent"].clone())
        .expect("the pane is listed")
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_spawned_pane_names_its_parent_and_keeps_it_when_the_parent_exits() {
    let server = common::ServerGuard::builder("child-panes")
        .seed_command("exec sleep 600")
        .start();
    let shell = common::InPane::new();
    let [sh, serve] = shell.argv();
    let agent = json(&server, &["spawn", "--json", "--", &sh, &serve])["terminal_id"].to_string();
    let agent = format!("@{agent}");
    let explicit = spawn(&server, None, &["--parent", &agent]);
    let inherited = spawn(&server, Some(&shell), &[]);
    let orphan = spawn(&server, Some(&shell), &["--parent", "none"]);
    assert_eq!(parent_of(&server, &agent), Value::Null);
    assert_eq!(parent_of(&server, &explicit), agent.as_str());
    assert_eq!(parent_of(&server, &inherited), agent.as_str());
    assert_eq!(parent_of(&server, &orphan), Value::Null);

    let killed = common::Out::of(&mut server.cmd_global(&["kill", "--yes", &agent]));
    assert!(killed.success(), "{killed:?}");
    assert_eq!(parent_of(&server, &explicit), agent.as_str());
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn a_spawn_from_a_pane_joins_its_session_and_directory() {
    let server = common::ServerGuard::builder("child-session")
        .seed_command("exec sleep 600")
        .start();
    let dir = tempfile::tempdir().expect("temp dir");
    let dir = dir.path().canonicalize().expect("canonical");
    let cwd = dir.to_str().expect("UTF-8");
    let alpha = common::InPane::new();
    let [sh, serve] = alpha.argv();
    let new = |args: &[&str]| json(&server, &[&["new", "--json"], args].concat());
    new(&["-s", "alpha", "-c", cwd, "--", &sh, &serve]);
    new(&["-s", "beta", "--", "sleep", "600"]);
    let show = |pane: &str| json(&server, &["resource", "show", pane, "--json"]);

    let child = show(&spawn(&server, Some(&alpha), &[]));
    assert_eq!(child["session"], "alpha", "{child}");
    assert_eq!(child["cwd"], cwd, "{child}");

    let mut left = server.cmd_global(&["spawn", "--json", "--", "sleep", "600"]);
    let left = common::Out::of(left.env("PHUX_TERMINAL_ID", "9999")).json();
    let outlived = show(&format!("@{}", left["terminal_id"]));
    assert_ne!(outlived["session"], "alpha", "{outlived}");
}
