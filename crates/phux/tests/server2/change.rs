//! What a person changes of a session in `phux2-attach`: how large panes are,
//! where tabs stand, names, and that something ends.

use phux_client_core::blocks::SessionView;
use phux_core::block::LayoutNode;

use crate::client::Client;
use crate::desk::{Desk, with_sh};
use crate::open::{has, server};

fn sees(client: &mut Client, what: &str, so: impl Fn(&SessionView) -> bool) {
    client.until(what, |client| client.mirror.view().is_some_and(&so));
}

fn names(view: &SessionView) -> Vec<Option<&str>> {
    view.tabs().map(|tab| tab.name.as_deref()).collect()
}

/// With the keys, with those of the resize mode, and with the pointer. The
/// others see it, and so does the program.
#[test]
fn a_divider_goes_where_it_is_put() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    desk.types(b"\x01L");
    desk.shows("no pane beside this one");
    desk.types(b"\x01%clear; stty size\r");
    desk.until("half of it", |screen| has(screen, true, "24 39"));
    desk.types(b"\x01Hstty size\r");
    desk.until("five more", |screen| has(screen, true, "24 44"));
    desk.types(b"\x01Rhhl\rstty size\r");
    desk.until("one more", |screen| has(screen, true, "24 45"));
    sees(&mut client, "the share", |view| {
        let tab = view.tabs().next().map(|tab| &tab.layout);
        // 34 of the 79 beside the divider.
        matches!(tab, Some(LayoutNode::Split(split)) if split.share.get() == 4304)
    });
    desk.types(b"\x1b[<0;35;5M\x1b[<32;25;5M\x1b[<32;21;5M\x1b[<0;21;5mstty size\r");
    desk.until("dragged", |screen| has(screen, true, "24 59"));
    // As far as it goes, and no further.
    desk.types(b"\x01H\x01H\x01H\x01H\x01H\x01H\x01Hstty size\r");
    desk.until("to the end", |screen| has(screen, true, "24 77"));
    desk.detaches();
}

/// It is asked first, and stays when the answer is no.
#[test]
fn what_is_to_end_is_asked_first() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    desk.types(b"\x01%clear; echo $((2+1))right\r");
    desk.until("a split", |screen| has(screen, true, "3right"));
    desk.types(b"\x01x");
    desk.shows("and what runs in it.");
    // What is typed is not for the pane while it is asked.
    desk.types(b"en");
    desk.until("it is gone again", |screen| {
        has(screen, true, "3right") && screen.iter().all(|line| !line.contains("what runs"))
    });
    desk.types(b"\x01xy");
    desk.until("only the left one", |screen| {
        has(screen, false, "2left") && screen.iter().all(|line| !line.contains('│'))
    });
    sees(&mut client, "one block", |view| view.blocks().count() == 1);
    desk.types(b"\x01cclear; echo $((3+1))second\r");
    desk.until("a second tab", |screen| has(screen, false, "4second"));
    desk.types(b"\x01X");
    desk.shows("End 1 terminal in this tab.");
    desk.types(b"y");
    desk.until("the first tab", |screen| has(screen, false, "2left"));
    sees(&mut client, "one tab", |view| view.tabs().count() == 1);
    desk.detaches();
}

#[test]
fn a_tab_gets_a_name_and_another_place() {
    let server = server();
    let mut client = with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))first", "2first");
    desk.types(b"\x01cclear; echo $((2+1))second\r");
    desk.until("the second tab", |screen| has(screen, false, "3second"));
    desk.types(b"\x01,");
    desk.shows("Rename tab");
    desk.types(b"build\r");
    sees(&mut client, "its name", |view| {
        names(view) == [None, Some("build")]
    });
    desk.types(b"\x01<");
    sees(&mut client, "its place", |view| {
        names(view) == [Some("build"), None]
    });
    // It is at the end, and what follows is typed.
    desk.types(b"\x01<clear; echo $((3+1))second\r");
    desk.until("still on screen", |screen| has(screen, false, "4second"));
    desk.types(b"\x01$");
    desk.shows("Rename session");
    desk.types(b"other\r");
    sees(&mut client, "the session's name", |view| {
        view.session().name == "other"
    });
    desk.detaches();
}
