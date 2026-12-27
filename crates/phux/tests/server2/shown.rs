//! What the server keeps of where a person was last.

use std::time::UNIX_EPOCH;

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::SessionKey;
use phux_core::block::{CloseTarget, LayoutNode, PlaceAt, Side, Stack};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{SessionRead, Showing};
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::ErrorCode;

use crate::cli::{phux, shows, with};
use crate::client::{Client, same};
use crate::life::{made, session, sh, with_sh};
use crate::server::{Server, until};

/// Say that the client draws the first block of its session.
fn draws(client: &mut Client) {
    let view = client.session_view();
    client.send(Showing {
        session: Some(view.session.key),
        tab: Some(view.tabs[0].key),
        block: Some(view.blocks[0].block.key),
        zoomed: None,
        visible: None,
    });
}

/// A person who has this session on their screen.
pub fn person(server: &Server, session: SessionKey) -> Client {
    let mut client = Client::new(&server.socket());
    client.watch(session);
    draws(&mut client);
    client
}

/// The session of this name.
pub fn named(server: &Server, name: &str) -> SessionKey {
    let sessions = Client::new(&server.socket()).host_view().sessions;
    let line = sessions.iter().find(|line| line.session.name == name);
    same(&line.unwrap().session.key)
}

/// What was shown when is told apart by the millisecond: wait for the next.
fn later(server: &Server) {
    let sessions = Client::new(&server.socket()).host_view().sessions;
    let last = sessions.iter().filter_map(|line| line.shown_at).max();
    until("the next millisecond", || {
        let now = UNIX_EPOCH.elapsed().unwrap().as_millis();
        (now > last?.0.into()).then_some(())
    });
}

/// Who names no session comes to the one shown last, also after a crash.
#[test]
fn the_session_shown_last_is_known() {
    let mut server = Server::new();
    let work = with_sh(&server).session.unwrap();
    let mut other = Client::new(&server.socket());
    let side = session(&mut other, "side");
    other.done(&Request::open_tab(side, None, &OpenTab::of(sh())));
    let last = |server: &Server| {
        let sessions = Client::new(&server.socket()).host_view().sessions;
        let last = sessions.iter().max_by_key(|line| line.shown_at)?;
        last.shown_at.map(|_| last.session.name.clone())
    };
    // The one a client gets that says no name, with a key or with zeros.
    let meant = |server: &Server, key: [u8; 16]| {
        let read = |request_id| SessionRead {
            request_id,
            caller: None,
            session: wire::SessionKey::from_bytes(key),
            host: None,
            name: Some(String::new()),
            asked_by: None,
        };
        match Client::new(&server.socket()).ask(|id| read(id).into()) {
            Ok(ToClient::SessionViewed(answer)) => Ok(answer.view.read().unwrap().session.name),
            Err(failed) => Err(failed.code),
            other => panic!("no session: {other:?}"),
        }
    };
    assert_eq!(last(&server), None);
    for (name, key) in [("side", side), ("work", work)] {
        let _person = person(&server, key);
        until(name, || (last(&server)? == name).then_some(()));
        later(&server);
    }
    server.crash();
    assert_eq!(last(&server).as_deref(), Some("work"));
    let found = meant(&server, [0; 16]);
    assert_eq!(found.as_deref(), Ok("work"), "though side is older");
    // A key that is gone leads to no other session.
    assert_eq!(meant(&server, [9; 16]), Err(ErrorCode::NotFound));

    // Of two that are open, it is the one where the keyboard moved.
    let mut one = person(&server, side);
    until("side", || (last(&server)? == "side").then_some(()));
    later(&server);
    let _other = person(&server, work);
    until("work", || (last(&server)? == "work").then_some(()));
    later(&server);
    one.done(&Request::open_tab(side, None, &OpenTab::of(sh())));
    let view = one.session_view();
    one.send(Showing {
        session: Some(view.session.key),
        tab: Some(view.tabs[1].key),
        block: None,
        zoomed: None,
        visible: None,
    });
    until("side again", || (last(&server)? == "side").then_some(()));
}

/// A command that only looks takes the pane that the person was in last, and
/// says so. One that writes, types or ends something does not guess.
#[test]
fn who_is_gone_is_answered_where_they_were_last() {
    let server = Server::new();
    with(&server, "side", &["cat"]);
    let first = with(&server, "work", &["sh", "-c", "echo first; exec cat"]);
    let said = phux(&server, &["snapshot", "--json"]).refusal();
    assert_eq!(said.0, "ambiguous_target");

    drop(person(&server, named(&server, "work")));
    let looked = until("it is known", || {
        let looked = phux(&server, &["snapshot"]);
        (looked.code == Some(0)).then_some(looked)
    });
    assert!(looked.out.contains("first"), "{looked:?}");
    let said = format!("this is {first} in work");
    assert!(looked.err.contains(&said), "{looked:?}");
    let shown = phux(&server, &["resource", "show", "--json"]).json();
    assert_eq!(shown["resource"], first);
    let kill = phux(&server, &["kill", "--yes"]);
    assert_ne!(kill.code, Some(0), "{kill:?}");
    shows(&server, &first, "first");
    for args in [
        &["agent", "set", "--json", "--name", "tests"][..],
        &["agent", "clear", "--json"],
        &["notify", "--json", "built"],
    ] {
        let refused = phux(&server, args);
        assert_eq!(refused.refusal().0, "ambiguous_target", "{args:?}");
        assert!(refused.err.contains("say which you mean"), "{refused:?}");
    }
}

/// Whoever comes back to a session comes back to the tab they were in, and to
/// the block that had the keyboard there.
#[test]
fn the_tab_and_block_shown_last_are_known() {
    let mut server = Server::new();
    let mut one = Client::new(&server.socket());
    let work = session(&mut one, "work");
    let tab = Request::open_tab(work, None, &OpenTab::of(sh()));
    let [first, second] = [(); 2].map(|()| made(&one.done(&tab)));
    let beside = PlaceAt::Beside {
        block: second,
        side: Side::Right,
        share: None,
    };
    let right = made(&one.done(&Request::open(&sh(), beside, None)));
    let tab_of = |client: &mut Client, block| {
        let view = client.session_view();
        let mut tabs = view.tabs.into_iter();
        let tab = tabs.find(|tab| same::<LayoutNode<Stack>>(&tab.layout).holds(block));
        tab.unwrap().key
    };
    let shows_as = |client: &mut Client, block, visible| {
        let tab = Some(tab_of(client, block));
        client.send(Showing {
            session: Some(same(&work)),
            tab,
            block: Some(same(&block)),
            zoomed: None,
            visible,
        });
    };
    let shows = |client: &mut Client, block| shows_as(client, block, None);
    let last = |client: &mut Client| {
        let on = client.session_view().last_shown?;
        Some((on.tab, on.block))
    };
    let at = |client: &mut Client, block| Some((tab_of(client, block), Some(same(&block))));
    assert_eq!(last(&mut one), None);

    let mut other = Client::new(&server.socket());
    other.watch(work);
    shows(&mut other, first);
    assert_eq!(last(&mut other), at(&mut other, first));
    shows(&mut one, second);
    // Only the keyboard moved, which is kept once this client is done there.
    shows(&mut one, right);
    assert_eq!(last(&mut one), at(&mut one, second));
    // A window that nobody looks at moves nobody, until it is seen again.
    let seen = Some(vec![same(&first)]);
    shows_as(&mut other, first, Some(vec![]));
    shows_as(&mut other, right, Some(vec![]));
    assert_eq!(last(&mut other), at(&mut other, second));
    shows_as(&mut other, first, seen);
    assert_eq!(last(&mut other), at(&mut other, first));
    shows_as(&mut one, second, Some(vec![same(&second)]));
    assert_eq!(
        last(&mut one),
        at(&mut one, first),
        "kept once it is done there"
    );
    shows_as(&mut one, second, Some(vec![]));
    shows_as(&mut one, right, Some(vec![same(&right)]));
    assert_eq!(last(&mut one), at(&mut one, right));
    drop(one);
    until("it is right", || {
        (last(&mut other) == at(&mut other, right)).then_some(())
    });
    // The other one was not used since: it takes nothing back.
    drop(other);
    server.crash();
    let mut one = Client::new(&server.socket());
    one.watch(work);
    assert_eq!(last(&mut one), at(&mut one, right));

    // It is gone from there, then so is the tab.
    let close = |block| Request::close(CloseTarget::Block(block), 0);
    let tab = tab_of(&mut one, right);
    one.done(&close(right));
    assert_eq!(last(&mut one), Some((tab, None)));
    one.done(&close(second));
    assert_eq!(last(&mut one), None);
}
