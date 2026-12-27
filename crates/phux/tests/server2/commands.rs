//! The command palette of `phux2-attach`, and the popup with the keys.

use crate::desk::{Desk, with_sh};
use crate::open::{has, server};

fn shows_no(desk: &Desk, text: &str) {
    desk.until(text, |screen| {
        screen.iter().all(|line| !line.contains(text))
    });
}

/// A command is found by a word of it and does what its key does. The one
/// that ran is on top the next time.
#[test]
fn a_chosen_command_runs_as_its_key_does() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    desk.types(b"\x01:");
    desk.shows("Commands");
    // Nothing that is not here yet.
    desk.types(b"sidebar");
    desk.until("only what is typed", |screen| {
        screen.concat().matches("sidebar").count() == 1
    });
    desk.types(b"\x1b");
    shows_no(&desk, "Commands");
    desk.types(b"\x01?split right\rclear; echo $((2+1))right\r");
    desk.until("a split", |screen| has(screen, true, "3right"));
    // One that asks does so.
    desk.types(b"\x01:kill pane\r");
    desk.shows("and what runs in it.");
    desk.types(b"y");
    desk.until("only the left one", |screen| {
        has(screen, false, "2left") && screen.iter().all(|line| !line.contains('│'))
    });
    desk.types(b"\x01:");
    desk.shows("Recent");
    desk.types(b"\x1b");
    shows_no(&desk, "Commands");
    desk.runs("echo $((3+1))left", "4left");
    desk.types(b"\x01:detach\r");
    desk.is_over();
}

/// Tabs are in it too, and are followed while it is open.
#[test]
fn a_tab_is_found_by_its_name() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))first", "2first");
    desk.types(b"\x01cclear; echo $((2+1))second\r");
    desk.until("the second tab", |screen| has(screen, false, "3second"));
    desk.types(b"\x01:");
    desk.shows("Commands");
    client.until("two tabs", |client| {
        let view = client.mirror.view();
        view.is_some_and(|view| view.tabs().count() == 2)
    });
    let tab = client.mirror.view().and_then(|view| view.tabs().next());
    let tab = tab.map(|tab| tab.key);
    let named = tab
        .map(|tab| phux_client_core::blocks::Request::rename_tab(tab, Some("quince".to_owned())));
    assert!(named.is_some());
    named.map(|named| client.done(&named));
    desk.types(b"quince");
    desk.shows("0 quince");
    desk.types(b"\r");
    desk.until("the first tab", |screen| has(screen, false, "2first"));
    desk.detaches();
}

/// It comes when nothing follows the prefix, and takes no key away.
#[test]
fn the_keys_are_shown_after_the_prefix() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    desk.types(b"\x01");
    desk.shows("Split right");
    assert!(
        !desk.screen().concat().contains("Settings"),
        "it is not here yet"
    );
    desk.types(b"%");
    shows_no(&desk, "Split right");
    desk.types(b"clear; echo $((2+1))right\r");
    desk.until("a split", |screen| has(screen, true, "3right"));
    // Escape ends the prefix with it, so what follows is typed.
    desk.types(b"\x01");
    desk.shows("Split right");
    desk.types(b"\x1b");
    shows_no(&desk, "Split right");
    desk.types(b"clear; echo d$((3+1))\r");
    desk.until("typed", |screen| has(screen, true, "d4"));
    desk.detaches();
}
