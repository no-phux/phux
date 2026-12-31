//! Blocks that count as started by another, and what a kill says of them.

use serde_json::Value;

use crate::cli::{phux, with};
use crate::server::Server;

/// The blocks of a session as `phux ls` says it.
fn blocks(server: &Server, session: &str) -> Vec<Value> {
    let listed = phux(server, &["ls", "--json", session]).json();
    listed["blocks"].as_array().cloned().unwrap_or_default()
}

#[track_caller]
fn does(server: &Server, args: &[&str]) {
    let said = phux(server, args);
    assert_eq!(said.code, Some(0), "{args:?} {said:?}");
}

/// Who started a block, as `phux ls` says it.
fn started_by(server: &Server, at: &str) -> Value {
    let listed = phux(server, &["ls", "--json"]).json();
    let mut blocks = listed["blocks"].as_array().into_iter().flatten();
    let found = blocks.find(|block| block["at"] == at);
    found.map_or(Value::Null, |block| block["started_by"].clone())
}

fn child_of(server: &Server, parent: &str) -> String {
    let made = phux(server, &["spawn", "--parent", parent, "--", "cat"]);
    assert_eq!(made.code, Some(0), "{made:?}");
    made.out.trim().to_owned()
}

#[test]
fn a_parent_is_named_from_outside() {
    let server = Server::new();
    with(&server, "other", &["cat"]);
    let lead = with(&server, "work", &["cat"]);
    let key = blocks(&server, "work")[0]["id"].clone();
    let child = child_of(&server, &lead);
    let by = started_by(&server, &child);
    assert_eq!(by["kind"], "block", "{by}");
    assert_eq!(by["block"]["block"], key, "{by}");
    assert_eq!(by["evidence"], "unconfirmed", "{by}");
    assert_eq!(blocks(&server, "work").len(), 2, "beside its parent");

    let none = child_of(&server, "none");
    assert_eq!(started_by(&server, &none)["kind"], "owner");
    let gone = phux(&server, &["spawn", "--parent", "@99", "--", "cat"]);
    assert_ne!(gone.code, Some(0), "{gone:?}");
}

/// They go on running unless somebody says otherwise, and the question before
/// it counts them.
#[test]
fn a_kill_says_what_was_started_from_the_block() {
    let server = Server::new();
    let lead = with(&server, "work", &["cat"]);
    with(&server, "other", &["cat"]);
    let first = child_of(&server, &lead);
    let below = child_of(&server, &first);
    does(&server, &["mv", &below, "other"]);
    let asked = phux(&server, &["kill", &lead]);
    assert_eq!(asked.code, Some(2), "{asked:?}");
    let says = format!("2 panes started from there go on: {below}, {first}");
    assert!(asked.err.contains(&says), "{asked:?}");

    does(&server, &["kill", "--yes", &lead]);
    let left = blocks(&server, "work");
    assert_eq!(left.len(), 1, "{left:?}");
    does(&server, &["kill", "--yes", "--children", &first]);
    assert_eq!(blocks(&server, "other").len(), 1);
}
