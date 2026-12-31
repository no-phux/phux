//! `phux pick` in a pane: its items are a question that any client answers.

use phux_protocol::v2::Reply;
use serde_json::json;

use crate::cli::{phux, shows, with};
use crate::cli_asks::{answer, asks_in, open_in};
use crate::life::with_sh;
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

#[test]
fn several_are_picked_and_printed_in_the_order_of_the_input() {
    let server = Server::new();
    let mut client = with_sh(&server);
    let view = client.session_view();
    let block = client.mirror.view().unwrap().blocks().next().unwrap().key;
    let at = format!("@{}", view.blocks[0].block.alias.0);
    let picks = |word: &str| {
        let line = format!(
            "printf 'alpha\\nbeta  2h\\ngamma\\n' | {} pick --multi >{word}; echo {word}$?-$(tr '\\n' + <{word})",
            built("phux").display()
        );
        phux(&server, &["send-keys", &at, &line, "Enter"]).ok();
        asks_in(&server, &at)
    };
    let types = |keys: &[&str]| {
        phux(&server, &[&["send-keys", &at], keys].concat()).ok();
    };

    // A client gives those that were ticked.
    picks("told");
    let chosen = ["2", "1"].map(str::to_owned).into();
    client.replies(
        block,
        &Reply::Choice {
            chosen,
            custom: None,
        },
    );
    shows(&server, &at, "told0-beta 2h+gamma+");

    picks("typed");
    types(&["Enter"]);
    shows(&server, &at, "nothing chosen");
    types(&["3 1", "Enter"]);
    shows(&server, &at, "typed0-alpha+gamma+");

    picks("left");
    types(&["1 2", "Escape"]);
    shows(&server, &at, "left1-");
}
