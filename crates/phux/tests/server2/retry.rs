//! Commands that are asked again, that name nothing, or that nobody takes.

use std::time::{Duration, Instant};

use crate::cli::{phux, shows, with};
use crate::server::{Server, built, until};

const KEY: &str = "0123456789abcdef0123456789abcdef";

#[test]
fn a_kill_that_names_nothing_leaves_the_server() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let (code, _) = phux(&server, &["kill", "--json"]).refusal();
    assert_eq!(code, "usage_error");
    phux(&server, &["snapshot", "--json", &at]).json();
}

#[test]
fn a_kill_with_the_key_of_something_else_is_refused() {
    let server = Server::new();
    let at = with(&server, "work", &["cat"]);
    let spawn = ["spawn", "--json", "--session", "work"];
    let named = ["--idempotency-key", KEY, "--", "cat"];
    let made = phux(&server, &[&spawn[..], &named[..]].concat()).json();
    let kill = |at: &str| {
        phux(
            &server,
            &["kill", "--json", "--yes", "--idempotency-key", KEY, at],
        )
    };
    kill(&at).refusal();
    phux(&server, &["snapshot", "--json", &at]).json();
    // Also when there is nothing to kill: this key never killed anything.
    let made = format!("@{}", made["terminal_id"]);
    phux(&server, &["kill", "--json", "--yes", &made]).json();
    kill(&made).refusal();
}

#[test]
fn a_kill_that_is_asked_again_has_killed() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let other = with(&server, "other", &["cat"]);
    let kill = ["kill", "--json", "--yes", "--idempotency-key", KEY, "work"];
    phux(&server, &kill).json();
    phux(&server, &kill).json();
    // The name means another session by now, and that one stays.
    let again = with(&server, "work", &["cat"]);
    phux(&server, &kill).refusal();
    for at in [again, other] {
        phux(&server, &["snapshot", "--json", &at]).json();
    }
}

#[test]
fn a_spawn_that_is_asked_again_after_it_ended_is_no_failure() {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    let named = ["--session", "work", "--idempotency-key", KEY, "--"];
    let script = "read line; echo > over";
    let args = [
        &["spawn", "--json"][..],
        &named[..],
        &["/bin/sh", "-c", script],
    ];
    let args = args.concat();
    let first = phux(&server, &args).json();
    let at = format!("@{}", first["terminal_id"]);
    phux(&server, &["send-keys", &at, "Enter"]);
    until("it is gone", || {
        let there = phux(&server, &["snapshot", "--json", &at]);
        (there.code != Some(0)).then_some(())
    });
    let again = phux(&server, &args).json();
    assert_eq!(again["terminal_id"], first["terminal_id"]);
    assert_eq!(again["replayed"], true);
    assert!(again["block"].is_null() && again["session"].is_null());
}

/// It says after a while that nobody can tell, and other blocks go on.
#[test]
fn a_program_that_does_not_read_holds_up_nobody() {
    let server = Server::new();
    let script = "stty raw -echo; echo ready; exec sleep 1000";
    let deaf = with(&server, "deaf", &["/bin/sh", "-c", script]);
    let other = with(&server, "other", &["cat"]);
    shows(&server, &deaf, "ready");
    let start = Instant::now();
    let much = "a".repeat(100_000);
    let said = phux(&server, &["paste", "--json", &deaf, &much]);
    assert_eq!(said.refusal().1.as_deref(), Some("unknown"));
    assert!(start.elapsed() < Duration::from_secs(20));
    phux(&server, &["send-keys", "--json", &other, "b"]).json();
}

/// What is refused has made nothing.
#[test]
fn a_new_session_refused_inside_a_block_is_not_made() {
    let server = Server::new();
    let phux_path = built("phux").into_string().unwrap();
    let script = format!("{phux_path} new inner; echo code $?; exec cat");
    let at = with(&server, "work", &["/bin/sh", "-c", &script]);
    shows(&server, &at, "code 2");
    let sessions = phux(&server, &["ls", "--json"]).json()["sessions"].clone();
    let mut sessions = sessions.as_array().unwrap().iter();
    assert!(sessions.all(|one| one["name"] != "inner"));
}
