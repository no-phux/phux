//! What a person sees when the server goes away, and what is left after it.

use crate::desk::{Desk, cells, with_sh};
use crate::server::{Server, until};

const AWAY: &str = "The server went away.";

/// The server ends and comes back: the client waits, and enter starts the
/// shell again.
#[test]
fn it_waits_for_the_server_and_starts_the_shell_again() {
    let mut server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("echo $((40+2))", "42");
    assert!(server.end().success());
    desk.shows(AWAY);
    // What was there is still to be read.
    desk.shows("42");
    server.again();
    desk.shows("Press Enter to start it again.");
    desk.types(b"\r");
    desk.until("the note is gone", |screen| {
        !screen.iter().any(|line| line.contains("Press Enter"))
    });
    desk.runs("echo $((50+5))", "55");
    desk.runs("clear; stty size", "24 80");
    desk.detaches();
}

/// The same after one that had no time to end anything.
#[test]
fn it_comes_back_after_a_crash() {
    let mut server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("echo $((40+2))", "42");
    server.crash();
    desk.shows("Press Enter to");
    desk.types(b"\r");
    desk.until("the note is gone", |screen| {
        !screen.iter().any(|line| line.contains("Press Enter"))
    });
    desk.runs("echo $((50+5))", "55");
    desk.detaches();
}

/// One that stays away is not waited for without end.
#[test]
fn it_leaves_when_the_server_stays_away() {
    let mut server = Server::new();
    with_sh(&server);
    let mut desk = Desk::patient(server.home.path(), &server.dir(), "work", cells(80, 24), 1);
    desk.runs("echo $((40+2))", "42");
    assert!(server.end().success());
    leaves(&mut desk);
}

/// The keys work meanwhile.
#[test]
fn a_person_can_leave_while_the_server_is_away() {
    let mut server = Server::new();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("echo $((40+2))", "42");
    assert!(server.end().success());
    desk.shows(AWAY);
    desk.types(b"\x01d");
    leaves(&mut desk);
}

fn leaves(desk: &mut Desk) {
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(!status.success(), "{status:?}");
    desk.shows("the server is away.");
    assert!(desk.is_cooked());
}
