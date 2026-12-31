//! Reading back in what a block showed before.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{OnEnd, RunState};
use phux_protocol::v2::terminal::older_bytes;

use crate::client::Client;
use crate::life::{command, made, session, state};
use crate::server::Server;

/// Also those of a program that ended, which a view says at once: it ends with
/// its first picture.
#[test]
fn older_lines_outlive_their_program() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let mut opening = command(&["/bin/sh", "-c", "echo oldest; seq 1 12000; echo newest"]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&client.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    client.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let usual = client.open_view(block, Some((80, 24)));
    client.shows(usual, "newest");
    assert!(!client.views[&usual].text().contains("oldest"));
    let whole = client.open_view_with(block, Some((80, 24)), Some(older_bytes(0)));
    client.shows(whole, "newest");
    client.shows(whole, "oldest");
}

/// A client that attaches after a command ran still learns where its prompt
/// was and what was typed there, on the screen and above it.
#[test]
fn a_fresh_attach_has_the_marks_of_earlier_prompts() {
    let server = Server::new();
    let mut first = Client::new(&server.socket());
    let session = session(&mut first, "work");
    let script = r"p() { printf '\033]133;A\007$ \033]133;B\007%s\r\n\033]133;C\007' $1; }
        p early; seq 1 100; p late; echo done";
    let mut opening = command(&["/bin/sh", "-c", script]);
    opening.block.on_end = OnEnd::Keep;
    let block = made(&first.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    first.until("it ended", |client| {
        state(client, block) == Some(RunState::Ended)
    });
    let mut fresh = Client::new(&server.socket());
    let view = fresh.open_view_with(block, Some((80, 24)), Some(older_bytes(0)));
    fresh.shows(view, "done");
    let picture = String::from_utf8_lossy(&fresh.views[&view].bytes).into_owned();
    for typed in ["early", "late"] {
        let marked = format!("\x1b]133;B\x07{typed}");
        let Some((before, after)) = picture.split_once(&marked) else {
            panic!("nothing marks {typed}: {picture:?}");
        };
        assert!(before.contains("\x1b]133;A"), "{picture:?}");
        assert!(after.contains("\x1b]133;C\x07"), "{picture:?}");
    }
}
