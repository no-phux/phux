//! `phux play`: a recording is shown in a block of its own, as large as it was
//! recorded, and the block beside it is left alone.

use serde_json::Value;

use crate::cli::{phux, with};
use crate::server::{Server, until};

/// Another size, and a line feed that a terminal would take for a new line.
const CAST: &str = r#"{"version": 2, "width": 100, "height": 30, "timestamp": 1}
[0.000, "o", "\u001b[2J\u001b[Hbefore\r\n"]
[0.500, "r", "64x18"]
[0.600, "o", "after\r\nfive5\nX"]
"#;

fn cast(server: &Server) -> String {
    let at = server.home.path().join("a.cast");
    std::fs::write(&at, CAST).unwrap();
    at.display().to_string()
}

/// How it is once all was played.
fn ended(server: &Server, at: &str) -> Value {
    until("its end", || {
        let screen = phux(server, &["snapshot", "--json", at]).json();
        let title = screen["title"].as_str()?;
        title.ends_with("a.cast (ended)").then_some(screen)
    })
}

#[test]
fn a_recording_is_shown_in_a_block_of_its_own() {
    let server = Server::new();
    let beside = with(&server, "work", &["cat"]);
    let cast = cast(&server);
    let played = phux(&server, &["play", "--json", &cast, &beside]).json();
    let at = format!("@{}", played["terminal_id"]);
    assert_ne!(at, beside);
    assert_eq!(played["duration_ms"], 600, "{played}");
    until("the size it was recorded at", || {
        let screen = phux(&server, &["snapshot", "--json", &at]).json();
        ((&screen["cols"], &screen["rows"]) == (&100.into(), &30.into())).then_some(())
    });
    let screen = ended(&server, &at);
    assert_eq!((&screen["cols"], &screen["rows"]), (&64.into(), &18.into()));
    let lines = screen["lines"].as_array().unwrap();
    let lines: Vec<_> = lines[..4]
        .iter()
        .map(|line| line.as_str().unwrap())
        .collect();
    assert_eq!(lines, ["before", "after", "five5", "     X"]);
    let listed = phux(&server, &["ls", "--json", "work"]).json();
    let tabs = listed["blocks"].as_array().unwrap().iter();
    let mut tabs = tabs.map(|block| &block["place"]["tab"]);
    let tab = tabs.next();
    assert!(tabs.all(|other| Some(other) == tab), "{listed}");
    assert!(!phux(&server, &["snapshot", &beside]).out.contains("after"));
}

#[test]
fn it_is_played_as_it_was_asked() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let cast = cast(&server);
    let plays = |more: &[&str]| {
        let played = phux(&server, &[&["play", "--json", &cast], more].concat());
        format!("@{}", played.json()["terminal_id"])
    };
    let kept = ended(&server, &plays(&["--no-fit", "--speed", "50"]));
    assert_ne!(kept["cols"], 64);

    let closed = plays(&["--close", "--speed", "50"]);
    until("it closes", || {
        let said = phux(&server, &["snapshot", "--json", &closed]);
        (said.code == Some(1)).then_some(())
    });

    let again = plays(&["--loop", "--speed", "50"]);
    let recorded = server.home.path().join("again.cast");
    let recorded = recorded.to_str().unwrap();
    phux(&server, &["rec", &again, "-o", recorded, "--duration", "1"]).ok();
    let recorded = std::fs::read_to_string(recorded).unwrap();
    assert!(recorded.matches("before").count() > 2, "{recorded}");
}

#[test]
fn what_is_no_recording_opens_nothing() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let other = server.home.path().join("no.cast");
    std::fs::write(&other, "no recording\n").unwrap();
    for name in [other.to_str().unwrap(), "/none/no.cast"] {
        let said = phux(&server, &["play", name]);
        assert_eq!(said.code, Some(1), "{said:?}");
        assert!(said.err.contains("no.cast"), "{said:?}");
    }
    let listed = phux(&server, &["ls", "--json"]).json();
    assert_eq!(listed["blocks"].as_array().unwrap().len(), 1, "{listed}");
}
