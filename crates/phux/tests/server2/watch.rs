//! Several clients at once.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::RunState;

use crate::client::Client;
use crate::life::{command, made, session, sh, state};
use crate::server::Server;

#[test]
fn everyone_who_watches_has_the_same() {
    let server = Server::new();
    let mut one = Client::new(&server.socket());
    let session = session(&mut one, "work");
    let mut two = Client::new(&server.socket());
    two.watch(session);
    let block = made(&one.done(&Request::open_tab(session, None, &OpenTab::of(sh()))));
    for client in [&mut one, &mut two] {
        client.until("it runs", |client| {
            state(client, block) == Some(RunState::Running)
        });
    }
    let typing = one.open_view(block, Some((70, 20)));
    let looking = two.open_view(block, None);
    one.type_in(typing, "echo sa''me\n");
    one.shows(typing, "same");
    two.shows(looking, "same");
    // Who only looks can't type.
    two.type_in(looking, "exit\n");
    two.until("a refusal", |client| !client.refused.is_empty());

    one.done(&Request::rename_block(block, Some("tests".to_owned())));
    for client in [&mut one, &mut two] {
        client.until("a name", |client| {
            let view = client.mirror.view().unwrap();
            view.block(block).unwrap().name.as_deref() == Some("tests")
        });
    }
    let (read, view) = (two.read(), two.mirror.view().unwrap().clone());
    _ = two.mirror.read(read);
    assert_eq!(two.mirror.view(), Some(&view));
}

/// One that does not read gets a new picture when it does, and holds up
/// nobody.
#[test]
fn a_slow_client_slows_nobody() {
    let server = Server::new();
    let mut fast = Client::new(&server.socket());
    let session = session(&mut fast, "work");
    let mut slow = Client::new(&server.socket());
    let much = "read go; yes 0123456789012345678901234567890123456789 | head -c 12000000; \
                echo; echo all-of-it.; cat";
    let opening = command(&["/bin/sh", "-c", much]);
    let block = made(&fast.done(&Request::open_tab(session, None, &OpenTab::of(opening))));
    fast.until("it runs", |client| {
        state(client, block) == Some(RunState::Running)
    });
    let quick = fast.open_view(block, Some((80, 24)));
    let late = slow.open_view(block, None);
    fast.type_in(quick, "\n");
    fast.shows(quick, "all-of-it.");
    fast.type_in(quick, "still here\n");
    fast.until("both lines", |client| {
        client.views[&quick].text().matches("still here").count() == 2
    });
    // A picture has the lines, but not as they were written.
    slow.until("both lines", |client| {
        client.views[&late].text().matches("still here").count() == 2
    });
    assert!(slow.views[&late].cuts > 1, "it got all of it one by one");
}
