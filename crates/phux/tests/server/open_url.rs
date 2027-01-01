//! `phux open-url`: a program asks, and a person's client opens it.

use phux_client_core::blocks::AskForm;
use phux_protocol::v2::client::Hello;

use crate::cli::{phux, shows};
use crate::client::Client;
use crate::life::{with_sh, with_sh_at};
use crate::line::Computer;
use crate::person::configure;
use crate::server::{Server, built, until};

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
    let comes = |features: &[&str], only_looks| {
        let mut hello = Hello::new("a browser");
        hello.features = Some(features.iter().map(|&word| word.to_owned()).collect());
        hello.only_looks = Some(only_looks);
        let mut client = Client::greets(&server.socket(), hello);
        let seen = client.host_view();
        (client, seen)
    };
    // One that cannot open it, or whose person cannot say yes, is not waited for.
    for (n, (features, only_looks)) in [(&[][..], false), (&["open_link"], true)]
        .into_iter()
        .enumerate()
    {
        let _other = comes(features, only_looks);
        opens("https://acme.example/a", &format!("alone{n}-"));
        shows(&server, &at, &format!("alone{n}-1"));
    }
    shows(&server, &at, "no client here can open links");
    let (_browser, seen) = comes(&["made_up", "open_link"], false);
    let line = seen.clients.last().unwrap();
    assert_eq!(line.features, ["open_link"], "only what the server knows");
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
}

#[test]
fn a_link_is_asked_about_from_a_pane_only() {
    let server = Server::new();
    let said = phux(&server, &["open-url", "--json", "https://phux.sh"]).refusal();
    assert_eq!(said.0, "usage_error");
}

/// A program that opens a browser comes to the same question.
#[test]
fn the_browser_of_a_pane_is_that_of_the_person() -> Result<(), Box<dyn std::error::Error>> {
    let here = Computer::new()?;
    configure(here.home.path(), "[defaults]\nbrowser-shim = true\n")?;
    let mut server = here.starts(&[])?;
    let mut client = with_sh_at(&here.socket());
    let view = client.session_view();
    let key = client.mirror.view().unwrap().blocks().next().unwrap().key;
    let at = format!("@{}", view.blocks[0].block.alias.0);
    let mut hello = Hello::new("a browser");
    hello.features = Some(vec!["open_link".to_owned()]);
    let mut other = Client::greets(&here.socket(), hello);
    other.host_view();
    for (n, agrees) in [true, false].into_iter().enumerate() {
        // What is typed before the shell reads has no line of its own.
        until("the shell reads", || {
            let shown = here.phux(&["snapshot", &at]).ok()?.out;
            shown.trim_end().ends_with('$').then_some(())
        });
        let typed = format!("\"$BROWSER\" https://acme.example/{n}; echo over-{n}");
        here.does(&["send-keys", &at, &typed, "Enter"])?;
        let asked = client.confirms(key, agrees);
        let link = format!("https://acme.example/{n}");
        assert_eq!(asked.open_in.as_deref(), Some(&*link));
        until("it goes on", || {
            let shown = here.phux(&["snapshot", &at]).ok()?.out;
            shown.contains(&format!("\nover-{n}")).then_some(shown)
        });
    }
    let shown = here.phux(&["snapshot", &at])?.out;
    assert!(shown.contains("Open this on your own machine"), "{shown}");
    here.stops()?;
    server.wait()?;
    Ok(())
}
