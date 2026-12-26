//! Tags on blocks, and `#tag` across sessions.

use serde_json::Value;

use crate::cli::{phux, shows, with};
use crate::server::{Server, until};

type Tested = Result<(), Box<dyn std::error::Error>>;

#[test]
fn a_tag_names_blocks_in_two_sessions_and_no_other() -> Tested {
    let server = Server::new();
    let work = with(&server, "work", &["cat"]);
    let play = with(&server, "play", &["cat"]);
    let quiet = with(&server, "quiet", &["cat"]);
    for at in [&work, &play] {
        let said = phux(&server, &["tag", "add", "--json", at, "build"]);
        assert_eq!(said.code, Some(0), "{said:?}");
        let doc = said.json();
        assert_eq!(doc["action"], "add");
        assert_eq!(doc["terminals"][0]["tags"][0], "build");
    }
    let listed = phux(&server, &["tag", "ls", "--json", "#build"]);
    assert_eq!(listed.code, Some(0), "{listed:?}");
    let listed = listed.json();
    let rows = listed["terminals"].as_array().ok_or("no list")?;
    assert_eq!(rows.len(), 2, "{rows:?}");
    let named: Vec<_> = rows
        .iter()
        .map(|row| row["terminal"].as_str().unwrap_or_default())
        .collect();
    assert!(named.contains(&work.as_str()), "{named:?}");
    assert!(named.contains(&play.as_str()), "{named:?}");
    assert!(!named.contains(&quiet.as_str()), "{named:?}");

    let missed = phux(&server, &["tag", "ls", "--json", "#gone"]);
    assert_ne!(missed.code, Some(0), "a tag on nothing is a miss");

    let killed = phux(&server, &["kill", "--yes", "--json", "#build"]);
    assert_eq!(killed.code, Some(0), "{killed:?}");
    let work_left = phux(&server, &["ls", "--json", "work"]);
    let play_left = phux(&server, &["ls", "--json", "play"]);
    assert_eq!(work_left.json()["blocks"].as_array().map(Vec::len), Some(0));
    assert_eq!(play_left.json()["blocks"].as_array().map(Vec::len), Some(0));
    let quiet_left = phux(&server, &["ls", "--json", "quiet"]);
    assert_eq!(
        quiet_left.json()["blocks"].as_array().map(Vec::len),
        Some(1)
    );
    Ok(())
}

/// As keys that are sent to a tag do.
#[test]
fn what_is_pasted_to_a_tag_goes_to_all_that_have_it() {
    let server = Server::new();
    let ats = ["work", "play"].map(|name| with(&server, name, &["cat"]));
    for at in &ats {
        phux(&server, &["tag", "add", at, "build"]).ok();
    }
    phux(&server, &["send", "--submit", "#build", "to all"]).ok();
    for at in &ats {
        shows(&server, at, "to all\nto all");
    }
}

/// A script that tried again would run it twice where it went in.
#[test]
fn a_tag_of_which_one_ended_says_which_had_it() -> Tested {
    let server = Server::new();
    with(&server, "work", &["cat"]);
    for _ in 0..2 {
        let kept = ["spawn", "--retain", "--session", "work", "--", "cat"];
        let at = phux(&server, &kept).out.trim().to_owned();
        phux(&server, &["tag", "add", &at, "build"]).ok();
    }
    let listed = phux(&server, &["tag", "ls", "--json", "#build"]).json();
    let at = |row: usize| listed["terminals"][row]["terminal"].as_str();
    let (first, second) = (at(0).ok_or("no first")?, at(1).ok_or("no second")?);
    phux(&server, &["send-keys", second, "C-d"]).ok();
    until("it ended", || {
        (phux(&server, &["send-keys", second, "x"]).code != Some(0)).then_some(())
    });
    for (verb, text) in [
        (&["send-keys"][..], "keys"),
        (&["paste"], "pasted"),
        (&["send", "--submit"], "sent"),
    ] {
        let to_tag = [verb, &["--json", "#build", text]].concat();
        let no = phux(&server, &to_tag);
        assert_ne!(no.code, Some(0), "{verb:?}");
        let error: Value = serde_json::from_str(no.err.trim())?;
        let error = &error["error"];
        let says = error["message"].as_str().unwrap_or_default();
        assert!(says.contains(&format!("{first} got it")), "{no:?}");
        assert_eq!(error["recovery"]["next_action"], "reconcile", "{no:?}");
        shows(&server, first, text);
    }
    Ok(())
}
