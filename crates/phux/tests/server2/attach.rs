//! `phux2-attach`, the 2.0 terminal UI, on a pseudo-terminal: the real
//! program against the real server.

use phux_client_core::blocks::{OpenTab, Request};
use phux_core::block::{PlaceAt, Side};

use crate::client::{Client, same};
use crate::desk::{Desk, cells, with_sh};
use crate::life::{command, made, session};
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
    assert_eq!(last(&server), None);
    for name in ["side", "work"] {
        let mut desk = Desk::new(&server, name);
        until(name, || (last(&server)? == name).then_some(()));
        desk.until("raw mode", |_| !desk.is_cooked());
        desk.detaches();
    }
    server.crash();
    assert_eq!(last(&server).as_deref(), Some("work"));

    // Of two that are open, it is the one where the keyboard moved.
    let mut desk = Desk::new(&server, "side");
    until("side", || (last(&server)? == "side").then_some(()));
    let _other = Desk::new(&server, "work");
    until("work", || (last(&server)? == "work").then_some(()));
    desk.types(b"\x01c");
    until("side again", || (last(&server)? == "side").then_some(()));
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
