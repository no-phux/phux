//! `phux ls --json --process`: every pane's process facet in one call,
//! matching what `phux resource show --json` reports for each.

use crate::common;

use serde_json::Value;

fn json(server: &common::ServerGuard, args: &[&str]) -> Value {
    common::Out::of(&mut server.cmd_global(args)).json()
}

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn ls_process_matches_resource_show_for_every_pane() {
    let server = common::ServerGuard::builder("ls-process")
        .seed_command("exec sleep 600")
        .start();
    json(&server, &["spawn", "--json", "--", "/bin/sleep", "600"]);
    let exited = json(
        &server,
        &[
            "spawn",
            "--json",
            "--retain=600",
            "--",
            "/bin/sh",
            "-c",
            "exit 3",
        ],
    );
    let exited = format!("@{}", exited["terminal_id"]);
    let wait = json(
        &server,
        &["resource", "wait", "--json", "--timeout", "20", &exited],
    );
    assert_eq!(wait["outcome"], "exited", "{wait}");

    let plain = json(&server, &["ls", "--json"]);
    assert!(plain["resources"][0].get("process").is_none(), "{plain}");
    let listing = json(&server, &["ls", "--json", "--process"]);
    let rows = listing["resources"].as_array().expect("resources");
    assert_eq!(rows.len(), 3, "{listing}");
    for row in rows {
        let id = row["id"].as_str().expect("id");
        let show = json(&server, &["resource", "show", "--json", id]);
        assert_eq!(row["process"], show["process"], "{id}");
        if id == exited {
            assert_eq!(row["process"]["exit"]["status"], 3, "{row}");
            assert!(row["process"]["foreground"].is_null(), "{row}");
        } else {
            let foreground = &row["process"]["foreground"];
            assert!(foreground["pgid"].as_i64().is_some(), "{row}");
            assert!(foreground["start_ms"].as_u64().is_some(), "{row}");
            assert_eq!(foreground["name"], "sleep", "{row}");
        }
    }
}
