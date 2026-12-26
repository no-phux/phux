//! What a program hears when it asks what is behind its text.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::SessionKey;
use phux_core::block::BlockKey;
use phux_protocol::v2::client::Hold;

use crate::client::Client;
use crate::life::{command, made, session};
use crate::server::Server;

/// Asks after each key, and shows the answers. With `at_once` it asks before the
/// first one too.
fn asks(client: &mut Client, session: SessionKey, at_once: bool) -> BlockKey {
    let first = if at_once { "ask;" } else { "" };
    let script = format!(
        "ask() {{ printf '\\033]11;?\\033\\\\'; head -c 25 | cut -c6-23 | tr -d '\\n'; printf .; }}
        stty raw -echo; {first} while :; do head -c 1 >/dev/null; ask; done"
    );
    let asks = command(&["/bin/sh", "-c", &script]);
    made(&client.done(&Request::open_tab(session, None, &OpenTab::of(asks))))
}

#[test]
fn a_program_hears_the_colors_of_whoever_said_them_last() {
    let server = Server::new();
    let mut one = Client::new(&server.socket());
    let session = session(&mut one, "work");
    let block = asks(&mut one, session, false);
    let first = one.open_view(block, Some((80, 24)));
    one.colors_in(first, 0, 0xee);
    one.type_in(first, "k");
    one.shows(first, "rgb:eeee/eeee/eeee.");

    let mut two = Client::new(&server.socket());
    two.watch(session);
    let second = two.open_view(block, Some((80, 24)));
    two.colors_in(second, 0xff, 0x11);
    two.type_in(second, "k");
    one.shows(first, "rgb:1111/1111/1111.");

    // One that starts asks before anyone looks at it.
    let early = asks(&mut one, session, true);
    let view = one.open_view(early, Some((80, 24)));
    one.shows(view, "rgb:1111/1111/1111.");

    // Who may not type has no say either, and is not told off for it.
    one.lease(block, Hold::Take, None).unwrap();
    two.colors_in(second, 0, 0xaa);
    let _ = two.lease(block, Hold::Release, None).unwrap_err();
    one.type_in(first, "k");
    one.until("the same answer", |one| {
        let shown = one.views[&first].text();
        shown.matches("rgb:1111/1111/1111.").count() == 2
    });
    assert!(two.refused.is_empty());
}
