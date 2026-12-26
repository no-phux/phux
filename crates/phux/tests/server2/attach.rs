//! `phux2-attach`, the 2.0 terminal UI, on a pseudo-terminal: the real
//! program against the real server.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{CloseTarget, LayoutNode, PlaceAt, Side, Stack};
use phux_protocol::v2 as wire;
use phux_protocol::v2::client::{SessionRead, Showing};
use phux_protocol::v2::server::ToClient;
use phux_protocol::wire::frame::ErrorCode;

use crate::cli::{phux, shows, with};
use crate::client::{Client, same};
use crate::desk::{Desk, cells, with_sh};
use crate::life::{command, made, session, sh};
use crate::server::{Server, until};

/// Attach, draw, type, resize, detach, and find it all there again.
#[test]
fn a_person_uses_a_session_and_comes_back_to_it() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    // Typed at once, before anything is drawn.
    desk.runs("echo $((40+2))", "42");
    desk.runs("stty size", "23 80");
    desk.resize(100, 30);
    desk.runs("clear; stty size", "29 100");
    desk.runs("kept=$((6*7000)); clear; echo a$kept", "a42000");
    desk.detaches();
    drop(desk);

    // The same shell, and what it showed, at another size.
    let mut desk = Desk::sized(server.home.path(), &server.dir(), "work", cells(60, 20));
    desk.shows("a42000");
    desk.runs("clear; echo b$kept; stty size", "b42000");
    desk.shows("19 60");
    desk.detaches();
}

/// Two panes: a line between them, and the keyboard goes where the person
/// looks or points.
#[test]
fn it_draws_every_pane_and_types_into_one() {
    let server = Server::new();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    client.until("the shell", |client| {
        client.mirror.view().unwrap().blocks().next().is_some()
    });
    let first = client.mirror.view().unwrap().blocks().next().unwrap().key;
    let right = command(&["/bin/sh", "-c", "stty -echo; printf ready; exec cat -v"]);
    let at = PlaceAt::Beside {
        block: first,
        side: Side::Right,
        share: None,
    };
    let block = made(&client.done(&Request::open(&right, at, None)));
    // Both are on one line, and the shell knows that it is narrower.
    desk.until("two panes", |screen| {
        screen[1].contains("2left") && screen[1].contains('│') && screen[1].contains("ready")
    });
    desk.runs_left("clear; stty size", "23 40");
    // A click there gives it the keyboard.
    desk.types(b"\x1b[<0;60;5M\x1b[<0;60;5mthere\r");
    desk.until("typed on the right", |screen| {
        screen.iter().any(|line| right_of(line).contains("there"))
    });
    // And the keys bring it back.
    desk.types(b"\x01h");
    desk.runs_left("clear; echo $((2+2))back", "4back");
    client.done(&Request::kill(phux_core::block::CloseTarget::Block(block)));
    // Someone else closed it, so its shell has its room once this shows it.
    desk.until("one pane", |screen| {
        screen.iter().all(|line| !line.contains('│'))
    });
    desk.runs("clear; stty size", "23 80");
    desk.detaches();
}

fn right_of(line: &str) -> &str {
    line.split_once('│').map_or("", |(_, right)| right)
}

impl Desk {
    /// [`Self::runs`] in the left of two panes.
    fn runs_left(&mut self, line: &str, output: &str) {
        self.types(format!("{line}\r").as_bytes());
        self.until(output, |screen| {
            let mut left = screen.iter().map(|line| line.split('│').next());
            left.any(|left| left.is_some_and(|left| left.trim_end() == output))
        });
    }
}

/// The signal of a new size is how people have a garbled screen drawn again,
/// so it draws all of it though the size is the same.
#[test]
fn it_draws_everything_again_at_the_same_size() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((40+2))", "42");
    desk.garble();
    desk.shows("garbled");
    desk.signals_its_size();
    desk.until("all of it again", |screen| {
        let has = |text: &str| screen.iter().any(|line| line.contains(text));
        has("42") && !has("garbled")
    });
    desk.detaches();
}

/// A program that reads nothing gets only so much kept for it, and whoever
/// types is told.
#[test]
fn it_says_when_typing_did_not_arrive() {
    let server = Server::new();
    let mut client = Client::new(&server.socket());
    let key = session(&mut client, "work");
    let deaf = command(&[
        "/bin/sh",
        "-c",
        "stty raw -echo; printf ready; exec sleep 60",
    ]);
    client.done(&Request::open_tab(key, None, &OpenTab::of(deaf)));
    let mut desk = Desk::new(&server, "work");
    desk.shows("ready");
    desk.types("x".repeat(200_000).as_bytes());
    desk.shows("Not all that was typed arrived");
    desk.detaches();
}

/// The session is made when there is none, with the person's own shell.
#[test]
fn it_makes_a_session_that_is_not_there() {
    let server = Server::new();
    let mut desk = Desk::new(&server, "new");
    let mut client = Client::new(&server.socket());
    let made = until("a session", || {
        let sessions = client.host_view().sessions;
        let line = sessions.iter().find(|line| line.session.name == "new")?;
        Some(same(&line.session.key))
    });
    client.watch(made);
    let view = client.mirror.view().unwrap();
    let flavors: Vec<_> = view
        .blocks()
        .map(|on| on.made_by.flavor.to_string())
        .collect();
    assert_eq!(flavors, ["shell"]);
    desk.until("raw mode", |_| !desk.is_cooked());
    desk.detaches();
}

/// When its last program ends there is nothing to attach to.
#[test]
fn it_leaves_when_nothing_is_left() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("echo $((40+2))", "42");
    desk.types(b"exit\r");
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(status.success(), "{status:?}");
    desk.shows("nothing is left in work");
    assert!(desk.is_cooked());
}

/// Someone else ends the whole session, and it does not stay on a picture
/// that nothing changes any more.
#[test]
fn it_leaves_when_the_session_is_killed() {
    let server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("echo $((40+2))", "42");
    phux(&server, &["kill", "--yes", "work"]).ok();
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(status.success(), "{status:?}");
    desk.shows("work has ended");
    assert!(desk.is_cooked());
}

/// Who names no session comes to the one shown last, also after a crash.
#[test]
fn the_session_shown_last_is_known() {
    let mut server = Server::new();
    with_sh(&server);
    session(&mut Client::new(&server.socket()), "side");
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
    for name in ["side", "work"] {
        let mut desk = Desk::new(&server, name);
        until(name, || (last(&server)? == name).then_some(()));
        desk.until("raw mode", |_| !desk.is_cooked());
        desk.detaches();
    }
    server.crash();
    assert_eq!(last(&server).as_deref(), Some("work"));
    let found = meant(&server, [0; 16]);
    assert_eq!(found.as_deref(), Ok("work"), "though side is older");
    // A key that is gone leads to no other session.
    assert_eq!(meant(&server, [9; 16]), Err(ErrorCode::NotFound));

    // Of two that are open, it is the one where the keyboard moved.
    let mut desk = Desk::new(&server, "side");
    until("side", || (last(&server)? == "side").then_some(()));
    let _other = Desk::new(&server, "work");
    until("work", || (last(&server)? == "work").then_some(()));
    desk.types(b"\x01c");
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

    let mut desk = Desk::new(&server, "work");
    desk.shows("first");
    desk.detaches();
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

/// It says why, and leaves the terminal alone.
#[test]
fn it_says_that_there_is_no_server() {
    let home = tempfile::tempdir().unwrap();
    let dir = home.path().join("two");
    let mut desk = Desk::sized(home.path(), &dir, "work", cells(80, 24));
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(!status.success());
    desk.shows("no 2.0 server answers in");
    assert!(desk.is_cooked());
}
