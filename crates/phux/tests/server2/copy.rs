//! Selecting and copying in `phux2-attach`. What is copied goes to the
//! person's own terminal, which has the clipboard.

use crate::desk::{Desk, with_sh};
use crate::open::{has, server};

/// What tells a terminal to set the clipboard to this, in base64.
fn set(text: &str) -> String {
    format!("\x1b]52;c;{text}\x07")
}

fn copies(desk: &Desk, lines: usize, text: &str) {
    let plural = if lines == 1 { "" } else { "s" };
    desk.shows(&format!("Copied {lines} line{plural}."));
    assert!(desk.was_written(&set(text)), "{}", desk.screen().join("\n"));
}

#[test]
fn keys_select_and_copy() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo $((1+1))left", "2left");
    desk.types(b"\x01[");
    desk.shows("Copy mode");
    desk.types(b"k0v$y");
    copies(&desk, 1, "MmxlZnQ=");
    // It is over, and none of that was typed.
    desk.runs("echo $((2+1))left", "3left");
    desk.until("no more of it", |screen| {
        screen.iter().all(|line| !line.contains("Cop"))
    });
    desk.types(b"\x01[");
    desk.shows("Copy mode");
    desk.types(b"q");
    desk.runs("echo $((3+1))left", "4left");
    desk.detaches();
}

#[test]
fn the_pointer_selects_and_copies() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs(
        "clear; printf 'one two\\nthree\\n'; echo $((1+1))end",
        "2end",
    );
    desk.types(b"\x1b[<0;1;2M\x1b[<32;3;3M\x1b[<32;5;3M\x1b[<0;5;3m");
    copies(&desk, 2, "b25lIHR3bwp0aHJlZQ==");
    // Twice on a word.
    desk.types(b"\x1b[<0;6;2M\x1b[<0;6;2m\x1b[<0;6;2M\x1b[<0;6;2m");
    copies(&desk, 1, "dHdv");
    // Once is nothing, and the keys are the program's again.
    desk.types(b"\x1b[<0;1;4M\x1b[<0;1;4m");
    desk.runs("echo $((2+1))end", "3end");
    // In a pane that is not on the left.
    desk.types(b"\x01%clear; echo $((3+1))right\r");
    desk.until("a split", |screen| has(screen, true, "4right"));
    desk.types(b"\x1b[<0;44;2M\x1b[<0;44;2m\x1b[<0;44;2M\x1b[<0;44;2m");
    copies(&desk, 1, "NHJpZ2h0");
    desk.detaches();
}

/// The oldest lines are not here when the selection begins.
#[test]
fn a_selection_holds_while_older_lines_come() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; seq 1 12000; echo $((40+2))end", "42end");
    desk.detaches();
    drop(desk);

    let mut desk = Desk::new(&server, "work");
    desk.shows("42end");
    desk.types(b"\x01[kVg");
    desk.until("the first line", |screen| {
        screen[1].split_whitespace().next() == Some("1")
    });
    desk.types(b"y");
    desk.shows("Copied 12001 lines.");
    desk.detaches();
}
