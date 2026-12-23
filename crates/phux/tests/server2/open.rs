//! Panes and tabs that a person opens in `phux2-attach`, with the keys of
//! their own config.

use std::time::Duration;

use phux_client_core::blocks::SessionView;

use crate::client::Client;
use crate::desk::{Desk, with_sh};
use crate::server::{Server, until};

/// What is on one side of the line between two panes.
fn side(line: &str, right: bool) -> &str {
    let (left, rest) = line.split_once('│').unwrap_or((line, ""));
    if right { rest } else { left }.trim_end()
}

pub fn has(screen: &[String], right: bool, text: &str) -> bool {
    screen.iter().any(|line| side(line, right) == text)
}

/// A server for someone whose own shell, whatever it is, asks them nothing.
pub fn server() -> Server {
    let server = Server::new();
    std::fs::write(server.home.path().join(".zshrc"), "").unwrap();
    server
}

/// Wait until the server says where the only program is.
fn is_in(client: &mut Client, directory: &str) {
    let is_there = |view: &SessionView| {
        let block = view.blocks().next()?.key;
        let status = view.live_of(block)?.status.as_ref()?;
        Some(status.directory.as_ref()?.ends_with(directory))
    };
    client.until(directory, |client| {
        client.mirror.view().and_then(is_there) == Some(true)
    });
}

/// What is typed after the keys is for the new pane, though it is not there
/// yet, and its shell starts where the other one is.
#[test]
fn a_split_gets_what_is_typed_after_it() {
    let server = server();
    let mut client = with_sh(&server);
    std::fs::create_dir(server.home.path().join("deep")).unwrap();
    let mut desk = Desk::new(&server, "work");
    desk.runs("cd deep; echo $((1+1))deep", "2deep");
    is_in(&mut client, "/deep");
    // What the server says comes in order, so now the desk knows it too.
    desk.runs("clear; echo $((1+1))left", "2left");
    desk.types(b"\x01%clear; stty size; basename $PWD; echo $((2+1))right\r");
    desk.until("typed on the right", |screen| {
        has(screen, true, "24 39") && has(screen, true, "deep") && has(screen, true, "3right")
    });
    desk.until("not on the left", |screen| has(screen, false, "2left"));
    // The keys go on from the pane they were typed for.
    desk.types(b"\x01hclear; echo $((3+1))left\r");
    desk.until("back on the left", |screen| has(screen, false, "4left"));
    // Below this one, and then back to it with the key that goes round.
    desk.types(b"\x01\"clear; stty size\r");
    desk.until("below", |screen| {
        screen.iter().any(|line| line.contains('─')) && has(screen, false, "11 40")
    });
    desk.types(b"\x01oclear; echo $((4+1))right\r");
    desk.until("the next one", |screen| has(screen, true, "5right"));
    // Only this one, and all of them again.
    desk.types(b"\x01z");
    desk.until("only one", |screen| {
        screen.iter().all(|line| !line.contains('│')) && has(screen, false, "5right")
    });
    desk.types(b"\x01z");
    desk.until("all of them", |screen| has(screen, true, "5right"));
    desk.detaches();
}

/// The same for a tab, and the keys that go from one to another.
#[test]
fn a_new_tab_gets_what_is_typed_after_it() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))first", "2first");
    desk.types(b"\x01cecho $((2+1))second\r");
    desk.until("the second tab", |screen| {
        has(screen, false, "3second") && !has(screen, false, "2first")
    });
    client.until("two tabs", |client| {
        client
            .mirror
            .view()
            .is_some_and(|view| view.tabs().count() == 2)
    });
    for (key, text) in [
        ("p", "2first"),
        ("n", "3second"),
        ("0", "2first"),
        ("t", "3second"),
    ] {
        desk.types(format!("\x01{key}").as_bytes());
        desk.until(text, |screen| has(screen, false, text));
    }
    desk.detaches();
}

/// The config of 1.x is followed, and what it asks for and is not here yet
/// is said.
#[test]
fn the_keys_are_those_of_the_persons_config() {
    let server = server();
    with_sh(&server);
    let config = server.home.path().join(".config/phux");
    std::fs::create_dir_all(&config).unwrap();
    let text = "[keybindings]\nprefix = 'C-b'\n[keybindings.prefix-table]\n\
        'v' = { action = 'split-pane', direction = 'vertical' }\n";
    std::fs::write(config.join("config.toml"), text).unwrap();
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    desk.types(b"\x02S");
    desk.shows("This terminal UI has no settings yet.");
    desk.types(b"\x02vclear; echo $((2+1))right\r");
    desk.until("a split", |screen| {
        has(screen, true, "3right") && has(screen, false, "2left")
    });
    desk.until("it is told once", |screen| {
        screen.iter().all(|line| !line.contains("has no settings"))
    });
    desk.types(b"\x02d");
    let status = until("it ends", || desk.child.try_wait().unwrap());
    assert!(status.success(), "{status:?}");
}

/// An arrow can come in two parts. A terminal with the kitty keyboard has
/// another sequence for the escape key, so more time is left for the rest.
#[test]
fn an_arrow_in_two_parts_is_one_key() {
    let server = server();
    with_sh(&server);
    let config = server.home.path().join(".config/phux");
    std::fs::create_dir_all(&config).unwrap();
    let text = "[keybindings.prefix-table]\n'Right' = 'settings'\n";
    std::fs::write(config.join("config.toml"), text).unwrap();
    let mut desk = Desk::new(&server, "work");
    until("the question", || desk.was_written("\x1b[?u").then_some(()));
    desk.types(b"\x1b[?5u");
    let told = |desk: &Desk| {
        let screen = desk.screen();
        screen.iter().any(|line| line.contains("has no settings"))
    };
    // A busy machine may take longer than the client waits, but not always.
    let is_one = (0..20).any(|_| {
        desk.types(b"\x01\x1b");
        std::thread::sleep(Duration::from_millis(40));
        desk.types(b"[C");
        std::thread::sleep(Duration::from_millis(200));
        told(&desk)
    });
    assert!(is_one, "{}", desk.screen().join("\n"));
    desk.detaches();
}

/// A config that can't be read is said, and the usual keys work.
#[test]
fn a_broken_config_leaves_the_usual_keys() {
    let server = server();
    with_sh(&server);
    let config = server.home.path().join(".config/phux");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(config.join("config.toml"), "[keybindings\n").unwrap();
    let mut desk = Desk::new(&server, "work");
    desk.shows("config error");
    desk.detaches();
}

/// Panes get no smaller than can be drawn.
#[test]
fn a_pane_with_no_room_is_not_split() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    for _ in 0..4 {
        desk.types(b"\x01\"");
    }
    desk.shows("There is no room for another pane here.");
    let tabs = |client: &Client| {
        let view = client.mirror.view()?;
        Some(view.blocks().count())
    };
    client.until("the panes that fit", |client| tabs(client) == Some(4));
    desk.detaches();
}
