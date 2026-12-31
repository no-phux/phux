//! What a client is sent when it opens a block at a size of its own.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::BlockKey;
use phux_protocol::ids::StreamId;

use crate::client::Client;
use crate::life::{command, made, session};
use crate::server::Server;

/// A block with a long history at 80 by 24, and a view of it that gives way.
fn long(server: &Server) -> (Client, StreamId, BlockKey) {
    let mut client = Client::new(&server.socket());
    let session = session(&mut client, "work");
    let script = "stty -echo; seq 1 4000; echo drawn; exec cat";
    let opening = OpenTab::of(command(&["/bin/sh", "-c", script]));
    let block = made(&client.done(&Request::open_tab(session, None, &opening)));
    let view = client.open_view_beside(block, Some((80, 24)));
    client.shows(view, "drawn");
    (client, view, block)
}

/// The size goes with the request, so the first picture has it. A second one
/// would be the whole history again, which is seconds on a line that loses
/// packets.
#[test]
fn a_block_opened_at_another_size_is_drawn_once() {
    let server = Server::new();
    let (mut other, beside, block) = long(&server);
    let mut client = Client::new(&server.socket());
    let view = client.open_view(block, Some((50, 30)));
    client.shows(view, "drawn");
    // Whoever had it at the old size gets another picture once the new one settles.
    other.until("a picture at the new size", |other| {
        let shown = &other.views[&beside];
        let size = shown.size.as_ref();
        shown.cuts > 1 && size.is_some_and(|size| (size.width, size.height) == (50, 30))
    });
    client.type_in(view, "typed\n");
    client.shows(view, "typed");
    let shown = &client.views[&view];
    let size = shown.size.as_ref().map(|size| (size.width, size.height));
    assert_eq!((size, shown.cuts), (Some((50, 30)), 1));
}

/// Its lines were wrapped anew on the way, so the first picture won't do.
#[test]
fn a_block_that_goes_back_to_its_size_is_drawn_again() {
    let server = Server::new();
    let (_other, _, block) = long(&server);
    let mut client = Client::new(&server.socket());
    let view = client.open_view(block, Some((50, 30)));
    client.resize(view, 20, 5);
    client.resize(view, 50, 30);
    client.until("another picture at that size", |client| {
        let shown = &client.views[&view];
        let size = shown.size.as_ref();
        shown.cuts > 1 && size.is_some_and(|size| (size.width, size.height) == (50, 30))
    });
}
