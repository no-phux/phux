//! `phux open-url`: a program asks, and a person's client opens it.

use phux_client_core::blocks::AskForm;

use crate::cli::{phux, shows};
use crate::desk::{Desk, with_sh};
use crate::server::{Server, built};

/// Whoever asks learns whether the person agreed, and nothing is typed.
#[test]
fn a_person_says_whether_a_link_is_opened() {
    let server = Server::new();
    let mut client = with_sh(&server);
    let view = client.session_view();
    let block = client.mirror.view().unwrap().blocks().next().unwrap().key;
    let at = format!("@{}", view.blocks[0].block.alias.0);
    let opens = |link: &str, word: &str| {
        let line = format!("{} open-url {link}; echo {word}$?", built("phux").display());
        phux(&server, &["send-keys", &at, &line, "Enter"]).ok();
    };
    opens("https://acme.example/a", "alone");
    shows(&server, &at, "alone1");
    shows(&server, &at, "nobody is attached");

    let desk = Desk::new(&server, "work");
    // It is asked about as it reads when it is opened.
    opens("HTTPS://Acme.example/a?b", "agreed");
    let asked = client.confirms(block, true);
    assert_eq!(asked.form.known(), Some(&AskForm::OpenLink));
    assert_eq!(asked.open_in.as_deref(), Some("https://acme.example/a?b"));
    assert!(asked.title.contains("acme.example"));
    shows(&server, &at, "agreed0");

    opens("https://acme.example/b", "declined");
    client.confirms(block, false);
    shows(&server, &at, "declined1");

    for (link, word) in [
        ("https://bank.example@acme.example/", "named"),
        ("file:///etc/passwd", "file"),
    ] {
        opens(link, word);
        shows(&server, &at, &format!("{word}2"));
    }
    let asks = client.mirror.view().unwrap().live_of(block);
    assert!(asks.is_none_or(|live| live.asks.is_empty()));
    drop(desk);
}

#[test]
fn a_link_is_asked_about_from_a_pane_only() {
    let server = Server::new();
    let said = phux(&server, &["open-url", "--json", "https://phux.sh"]).refusal();
    assert_eq!(said.0, "usage_error");
}
