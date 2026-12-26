//! `snapshot` on a 2.0 server, beyond the screen of one block.

use phux_protocol::v2::client::Showing;
use serde_json::Value;

use crate::cli::{phux, shows, with};
use crate::client::{Client, same};
use crate::server::{Server, built, until};

/// In a block it is about the session that one is in, whatever a person looks
/// at elsewhere.
#[test]
fn a_snapshot_without_a_target_is_of_the_session_one_is_in() {
    let server = Server::new();
    let other = with(&server, "other", &["cat"]);
    let mut person = Client::new(&server.socket());
    let host = person.host_view();
    let line = host
        .sessions
        .iter()
        .find(|line| line.session.name == "other");
    let key = line.unwrap().session.key;
    person.watch(same(&key));
    let block = person.mirror.view().unwrap().blocks().next().unwrap().key;
    person.send(Showing {
        session: Some(key),
        tab: None,
        block: Some(same(&block)),
        zoomed: None,
        visible: None,
    });
    until("it is shown", || {
        let said = phux(&server, &["snapshot", "--json"]);
        let said: Value = serde_json::from_str(&said.out).ok()?;
        (said["pane"].as_u64() == other[1..].parse().ok()).then_some(())
    });

    let phux_path = built("phux").into_string().unwrap();
    let script =
        format!("( {phux_path} snapshot --json > own 2>&1; echo over > done ) & wait; exec cat");
    let at = with(&server, "work", &["/bin/sh", "-c", &script]);
    let read = |name: &str| std::fs::read_to_string(server.home.path().join(name)).ok();
    until("it is done", || read("done"));
    let own = read("own").unwrap();
    let own: Value = serde_json::from_str(&own).expect(&own);
    assert_eq!(own["pane"].to_string(), at[1..]);
}

/// All of a tab, with its colours, and no block gets another size for it.
#[test]
fn a_rendered_snapshot_is_the_session_as_a_client_draws_it() {
    let server = Server::new();
    let red = "printf '\\033[31mred\\033[0m'; exec cat";
    let left = with(&server, "work", &["/bin/sh", "-c", red]);
    let args = [
        "spawn", "--json", "--target", &left, "--split", "vertical", "--",
    ];
    let beside = phux(
        &server,
        &[&args[..], &["sh", "-c", "echo beside; exec cat"]].concat(),
    );
    let right = format!("@{}", beside.json()["terminal_id"]);
    shows(&server, &left, "red");
    shows(&server, &right, "beside");
    let size = || {
        let screen = phux(&server, &["snapshot", "--json", &left]).json();
        (screen["cols"].clone(), screen["rows"].clone())
    };
    let had = size();

    let drawn = [
        "snapshot",
        "--rendered",
        "--cols",
        "90",
        "--rows",
        "20",
        "work",
    ];
    let frame = phux(&server, &[&drawn[..], &["--json"]].concat()).json();
    assert_eq!((&frame["cols"], &frame["rows"]), (&90.into(), &20.into()));
    let is_red = |cell: &Value| cell["grapheme"] == "r" && cell["style"]["fg"] != "default";
    let cells = frame["cells"].as_array().unwrap();
    let cell = cells.iter().find(|cell| cell["grapheme"] == "r").unwrap();
    assert!(cells.iter().any(is_red), "{cell}");
    let plain = phux(&server, &drawn);
    let mut lines = plain.out.lines();
    let row = lines.find(|line| line.contains("red"));
    assert!(row.is_some_and(|row| row.contains("beside")), "{plain:?}");
    assert_eq!(size(), had);

    let gone = phux(&server, &["snapshot", "--rendered", "--json", "gone"]);
    assert_eq!(gone.refusal().0, "no_such_target");
}

#[test]
fn a_snapshot_reads_what_ended_and_is_kept() {
    let server = Server::new();
    phux(&server, &["new", "--json", "--empty", "-s", "work"]).json();
    let program = "seq 1 123; printf '\\033[32mkept\\033[0m'";
    let args = ["spawn", "--retain", "--session", "work", "--"];
    let made = phux(&server, &[&args[..], &["/bin/sh", "-c", program]].concat());
    let at = made.out.trim();
    let ended = phux(&server, &["resource", "wait", "--json", at]).json();
    assert_eq!(ended["outcome"], "exited", "{ended}");
    let screen = phux(&server, &["snapshot", "--json", at]).json();
    assert!(screen["lines"].to_string().contains("kept"), "{screen}");
    let older = phux(&server, &["snapshot", "--json", "--scrollback=2", at]).json();
    assert_eq!(
        older["scrollback"],
        serde_json::json!(["99", "100"]),
        "{older}"
    );
    let page = phux(&server, &["snapshot", "--json", "--format", "html", at]);
    assert!(page.err.contains("its program is gone"), "{page:?}");
    let drawn = phux(&server, &["snapshot", "--rendered", at]);
    let is_drawn = drawn.out.contains("\n122\n") && drawn.out.contains("This ended.");
    assert!(is_drawn, "{drawn:?}");
}

#[test]
fn a_terminal_is_no_document() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let out = phux(&server, &["snapshot", "--json", "--out", "file", &at]);
    assert_eq!(out.refusal().0, "usage_error");
    assert!(!server.home.path().join("file").exists());
    let since = phux(&server, &["snapshot", "--json", "--since-agent", &at]);
    assert_eq!(since.refusal().0, "no_agent_record");
}
