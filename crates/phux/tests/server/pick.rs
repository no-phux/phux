//! `phux pick` in a pane: its items are a question that any client answers.

use serde_json::json;

use crate::cli::{phux, shows, with};
use crate::cli_asks::{answer, asks_in, open_in};
use crate::server::{Server, built, until};

#[test]
fn a_client_or_a_key_picks_and_the_question_is_over() {
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let picks = |word: &str| {
        let line = format!(
            "printf 'alpha\\nbeta  2h\\n' | {} pick >{word}; echo {word}$?-$(cat {word})",
            built("phux").display()
        );
        phux(&server, &["send-keys", &at, &line, "Enter"]).ok();
        asks_in(&server, &at)
    };
    let is_over = || {
        until("no question", || {
            open_in(&server, &at).is_null().then_some(())
        });
    };

    let id = picks("told");
    assert!(id.starts_with("pick-"), "{id}");
    let open = open_in(&server, &at);
    assert_eq!(open["suggestions"], json!(["alpha", "beta 2h"]), "{open}");
    // What is no item picks none, and it is asked again.
    answer(&server, &at, &id, "gamma").ok();
    assert_eq!(asks_in(&server, &at), id);
    answer(&server, &at, &id, "beta 2h").ok();
    shows(&server, &at, "told0-beta 2h");
    is_over();

    picks("typed");
    phux(&server, &["send-keys", &at, "1", "Enter"]).ok();
    shows(&server, &at, "typed0-alpha");
    is_over();

    picks("left");
    phux(&server, &["send-keys", &at, "Escape"]).ok();
    shows(&server, &at, "left1-");
    is_over();
}

#[test]
fn a_plain_kill_ends_it_and_takes_the_question_back() {
    let server = Server::new();
    let at = with(&server, "work", &["sh"]);
    let other = with(&server, "other", &["sh"]);
    let line = format!(
        "sh -c 'echo $$ >pid; exec {} pick a b'; echo ended$?",
        built("phux").display()
    );
    phux(&server, &["send-keys", &at, &line, "Enter"]).ok();
    asks_in(&server, &at);
    phux(&server, &["send-keys", &other, "kill $(cat pid)", "Enter"]).ok();
    shows(&server, &at, "ended1");
    assert!(open_in(&server, &at).is_null());
}
