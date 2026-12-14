//! `phux pane link` against a real server: the link names the pane, and the
//! id beside it is one `phux snapshot` takes.

use std::time::Duration;

use crate::common;

#[test]
#[ignore = "spawns a real phux server; run via `just e2e`."]
fn pane_link_names_the_pane_by_an_id_snapshot_takes() {
    let server = common::ServerGuard::builder("pane-link")
        .seed_command("printf link-probe; exec sleep 600")
        .start();
    let doc = server.json(&["pane", "link", "--json", "work"]);
    let id = doc["id"].as_str().expect("id").to_owned();
    assert!(id.starts_with('@'), "{doc}");
    assert_eq!(doc["link"], format!("phux://pane/{id}"), "{doc}");
    assert_eq!(
        server.success(&["pane", "link", &id]).trim(),
        format!("phux://pane/{id}")
    );
    common::await_value(
        "the pane's output through its copied id",
        Duration::from_secs(30),
        || server.success(&["snapshot", &id]),
        |screen| screen.contains("link-probe"),
    );
}
