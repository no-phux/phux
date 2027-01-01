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
