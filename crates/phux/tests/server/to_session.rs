//! `phux mv` into another session, and into one that it makes.

use crate::cli::{phux, with};
use crate::server::{Server, until};
use crate::verbs::{another, blocks, done, tab};

/// The number that the program of a block printed when it began.
fn began(server: &Server, at: &str) -> String {
    until("it says who it is", || {
        let shown = phux(server, &["snapshot", at]).out;
        let mut lines = shown.lines().map(str::trim);
        let said = lines.find(|line| line.starts_with("pid-"));
        said.map(str::to_owned)
    })
}

#[test]
fn a_block_and_a_tab_go_into_a_new_session_and_into_another() {
    let server = Server::new();
    let first = with(&server, "work", &["sh", "-c", "echo pid-$$; exec cat"]);
    let second = another(&server, "work");
    let third = another(&server, "work");
    done(&server, &["mv", &third, &second]);
    let runs = began(&server, &first);
    done(&server, &["resize", &first, "101x33"]);

    done(&server, &["mv", "--new-session", &first, "api"]);
    assert_eq!(blocks(&server, "work").len(), 2);
    assert_eq!(began(&server, &first), runs);
    let shown = phux(&server, &["snapshot", "--json", &first]).json();
    assert_eq!((&shown["cols"], &shown["rows"]), (&101.into(), &33.into()));
    assert!(tab(&blocks(&server, "api"), &first).is_string());

    // The whole tab, with its split, by any block in it.
    done(&server, &["mv", "--tab", &third, "api"]);
    let now = blocks(&server, "api");
    assert_eq!(now.len(), 3);
    assert_eq!(tab(&now, &second), tab(&now, &third));
    assert_ne!(tab(&now, &first), tab(&now, &third));

    let args = ["mv", "--json", "--new-session", "--tab", &second];
    let said = phux(&server, &args).json();
    let name = said["session"].as_str().unwrap();
    assert_eq!(blocks(&server, name).len(), 2);

    // A name that is taken moves nothing.
    let taken = phux(&server, &["mv", "--new-session", &first, "work"]);
    assert_ne!(taken.code, Some(0), "{taken:?}");
    // Neither does a tab beside a block.
    let beside = phux(&server, &["mv", "--tab", &first, &second]);
    assert_ne!(beside.code, Some(0), "{beside:?}");
    assert_eq!(blocks(&server, "api").len(), 1);
}
