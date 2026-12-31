//! What a program tells the terminal: the bell, notifications, the clipboard.

use std::error::Error;

use phux_client_core::blocks::{Happened, OpenTab, Opening, Request};
use phux_core::SessionKey;
use phux_core::block::{BlockKey, OnEnd, RunState};
use phux_protocol::v2::client::Showing;
use phux_protocol::v2::terminal::{BELL, NOTIFY, NOTIFY_BODY, Notify};

use crate::cli::phux;
use crate::client::{Client, same};
use crate::life::{command, made, session, state};
use crate::person::configure;
use crate::server::Server;

type Tested = Result<(), Box<dyn Error>>;

/// A server for a person with this config.
fn configured(text: &str) -> Result<Server, Box<dyn Error>> {
    let home = tempfile::tempdir()?;
    configure(home.path(), text)?;
    Ok(Server::at(home))
}

/// `sh` that shows nothing that is typed.
fn quiet(script: &str) -> Opening {
    command(&["/bin/sh", "-c", &format!("stty -echo; {script}")])
}

fn unseen(client: &Client, block: BlockKey) -> Option<Happened> {
    let live = client.mirror.view()?.live_of(block)?;
    live.unseen.as_ref()?.what.known().copied()
}

fn notified(client: &Client) -> Vec<Notify> {
    let said = client.said.iter();
    let said = said.filter(|(_, name, body)| name == NOTIFY && body.format.as_str() == NOTIFY_BODY);
    said.filter_map(|(.., body)| serde_json::from_slice(&body.bytes).ok())
        .collect()
}

fn note(title: &str, body: Option<&str>) -> Notify {
    Notify {
        title: title.to_owned(),
        body: body.map(str::to_owned),
        level: None,
    }
}

/// A person has these on their screen, and no other.
fn looks_at(session: SessionKey, blocks: &[BlockKey]) -> Showing {
    Showing {
        session: Some(same(&session)),
        tab: None,
        block: None,
        zoomed: None,
        visible: Some(blocks.iter().map(same).collect()),
    }
}

/// A bell stays until someone looks. A notification is heard once.
#[test]
fn a_bell_is_unseen_and_a_notification_is_told() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let rings = quiet("printf '\\007'; exec cat");
    let rings = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(rings))));
    client.until("a bell", |client| {
        unseen(client, rings) == Some(Happened::Bell)
    });
    client.until("its event", |client| {
        let said = client.said.iter();
        said.map(|(block, name, _)| (*block, name.as_str()))
            .eq([(rings, BELL)])
    });

    // The last words of a program count too, and of many the newest does.
    let many = "printf '\\033]9;one\\007\\033]9;two\\007\\033]777;notify;built;all of it\\007'";
    let mut ends = quiet(many);
    ends.block.on_end = OnEnd::Keep;
    let ends = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(ends))));
    client.until("the newest", |client| {
        notified(client)
            .last()
            .is_some_and(|note| note.title == "built")
    });
    assert_eq!(
        notified(&client).last(),
        Some(&note("built", Some("all of it")))
    );
    assert!(notified(&client).len() < 3);
    client.until("its bell", |client| {
        unseen(client, ends) == Some(Happened::Bell)
    });

    // Who comes later hears of the bell, and not of the notification.
    let mut later = Client::new(&server.socket());
    later.watch(session);
    assert_eq!(unseen(&later, ends), Some(Happened::Bell));
    assert_eq!(later.said, []);

    // A person who looks has seen it.
    client.send(looks_at(session, &[rings]));
    later.until("someone looks", |later| unseen(later, rings).is_none());
    assert_eq!(unseen(&later, ends), Some(Happened::Bell));
}

/// What a program prints while nobody looks is new until somebody does.
#[test]
fn output_is_unseen_until_someone_looks() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let echoes = quiet("echo first; read x; echo $x; exec cat");
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(echoes))));
    let is_new = |client: &Client| unseen(client, block) == Some(Happened::Output);
    client.until("its first words", is_new);
    client.send(looks_at(session, &[block]));
    client.until("they are seen", |client| unseen(client, block).is_none());

    client.send(looks_at(session, &[]));
    let view = client.open_view(block, Some((80, 24)));
    client.type_in(view, "second\n");
    client.until("the next ones", is_new);
}

/// `phux unseen` marks also what is on a screen, until it is there again.
#[test]
fn a_block_is_marked_as_unread_until_the_next_visit() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let block = made(&client.done(&Request::open_tab(
        session,
        None,
        &OpenTab::of(quiet("exec cat")),
    )));
    client.send(looks_at(session, &[block]));
    let is_new = |client: &Client| unseen(client, block) == Some(Happened::Output);
    let marked = phux(&server, &["unseen", "--json", "work"]).json();
    assert_eq!(marked["terminals"].as_array().map(Vec::len), Some(1));
    client.until("it is marked", is_new);
    let listed = phux(&server, &["ls", "--json", "work"]).json();
    assert_eq!(listed["sessions"][0]["unseen"], 0);
    client.send(looks_at(session, &[]));
    client.send(looks_at(session, &[block]));
    client.until("it is seen", |client| unseen(client, block).is_none());

    phux(&server, &["unseen", "work"]).ok();
    client.until("it is marked again", is_new);
    phux(&server, &["seen", "work"]).ok();
    client.until("the mark is taken", |client| {
        unseen(client, block).is_none()
    });
    assert_ne!(phux(&server, &["unseen", "@99"]).code, Some(0));
}

#[test]
fn a_person_can_have_no_notifications_from_programs() -> Tested {
    let server = configured("[notifications]\nfrom-programs = \"off\"\n")?;
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let mut asks = quiet("printf '\\033]9;one\\007'");
    asks.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(asks))));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    assert_eq!(unseen(&client, block), Some(Happened::Bell));
    assert_eq!(notified(&client), []);
    Ok(())
}

const COPIES: &str = "printf '\\033]52;c;Y29waWVk\\007'";
const COPIED: &str = "\x1b]52;c;Y29waWVk\x07";
const NOTIFIES: &str = "printf '\\033]9;built\\007'";

fn times(bytes: &[u8], text: &str) -> usize {
    String::from_utf8_lossy(bytes).matches(text).count()
}

/// Whoever comes later sees what is on the screen, and what was said before is
/// not said to them.
#[test]
fn a_first_picture_copies_and_notifies_nothing() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let script = format!("printf ready; read go; {COPIES}; {NOTIFIES}; printf done; exec cat");
    let block = OpenTab::of(quiet(&script));
    let block = made(&client.done(&Request::open_tab(session, None, &block)));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.type_in(view, "\n");
    client.shows(view, "done");
    client.until("its event", |client| !notified(client).is_empty());
    assert_eq!(notified(&client), [note("built", None)]);
    assert_eq!(times(&client.output, COPIED), 1);

    let mut later = Client::new(&server.socket());
    later.watch(session);
    let view = later.open_view(block, Some((80, 24)));
    later.shows(view, "done");
    let shown = later.views[&view].text();
    assert!(
        !shown.contains("\x1b]52") && !shown.contains("\x1b]9;"),
        "{shown:?}"
    );
    assert_eq!(notified(&later), []);
}

/// One that fell behind gets a picture in place of what it missed. The
/// notification is an event and comes once, however far behind it is.
#[test]
fn a_picture_in_place_of_what_was_missed_copies_nothing() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let much = "yes 0123456789012345678901234567890123456789 | head -c 9000000";
    let script = format!(
        "printf ready; read go; {much}; {COPIES}; {NOTIFIES}; {much}; echo; echo all-of-it.; exec cat"
    );
    let block = OpenTab::of(quiet(&script));
    let block = made(&client.done(&Request::open_tab(session, None, &block)));
    let mut slow = Client::new(&server.socket());
    slow.watch(session);
    let behind = slow.open_view(block, Some((80, 24)));
    slow.shows(behind, "ready");
    let first = slow.views[&behind].cuts;
    // It hears nothing until the other one has all of it.
    let view = client.open_view(block, Some((80, 24)));
    client.type_in(view, "\n");
    client.shows(view, "all-of-it.");
    slow.shows(behind, "all-of-it.");
    slow.until("the event", |slow| !notified(slow).is_empty());
    assert!(slow.views[&behind].cuts > first, "it missed nothing");
    assert_eq!(times(&slow.output, COPIED), 0);
    assert!(!slow.views[&behind].text().contains("\x1b]52"));
    assert_eq!(notified(&slow), [note("built", None)]);
}

/// A resize gives everyone a new picture, which may stand for a copy that
/// nobody was sent yet. It is heard all the same, and once.
#[test]
fn every_copy_is_heard_once_while_the_size_changes() {
    const COPIES: usize = 100_000;
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let script = format!(
        "printf ready; read go; i=0; while [ $i -lt {COPIES} ]; do i=$((i+1)); \
         printf '\\033]52;c;%s\\007' $i; done; printf all-of-it; exec cat"
    );
    let block = OpenTab::of(quiet(&script));
    let block = made(&client.done(&Request::open_tab(session, None, &block)));
    let view = client.open_view(block, Some((80, 24)));
    client.shows(view, "ready");
    client.type_in(view, "\n");
    let first = client.views[&view].cuts;
    let mut asked = first;
    while !client.output.ends_with(b"all-of-it") {
        let cuts = client.views[&view].cuts;
        if cuts >= asked {
            asked = cuts + 1;
            client.resize(view, 80 + cuts % 2, 24);
        }
        client.hear();
    }
    assert!(
        client.views[&view].cuts > first + 3,
        "too few pictures came meanwhile"
    );
    let output = String::from_utf8_lossy(&client.output);
    let heard = output.split("\x1b]52;c;").skip(1);
    let heard: Vec<&str> = heard.filter_map(|copy| copy.split('\x07').next()).collect();
    let all: Vec<String> = (1..=COPIES).map(|copy| copy.to_string()).collect();
    let lost = all
        .iter()
        .zip(&heard)
        .position(|(copy, heard)| copy != heard);
    assert_eq!((heard.len(), lost), (COPIES, None));
}
