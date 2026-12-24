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

/// Wait for what a copy says only after an earlier one said the same.
fn sets(desk: &Desk, text: &str) {
    desk.until(text, |_| desk.was_written(&set(text)));
}

#[test]
fn three_clicks_copy_a_line() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; echo one two; echo $((1+1))end", "2end");
    for _ in 0..3 {
        desk.types(b"\x1b[<0;6;2M\x1b[<0;6;2m");
    }
    sets(&desk, "b25lIHR3bw==");
    desk.detaches();
}

#[test]
fn alt_selects_a_block() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs("clear; printf 'abcd\\nefgh\\n'; echo $((1+1))end", "2end");
    desk.types(b"\x1b[<8;2;2M\x1b[<40;3;3M\x1b[<8;3;3m");
    copies(&desk, 2, "YmMKZmc=");
    desk.detaches();
}

#[test]
fn control_selects_over_a_program_that_uses_the_pointer() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    let asks = "clear; echo one two; printf '\\033[?1000h\\033[?1006h'; echo $((1+1))end; cat";
    desk.runs(asks, "2end");
    // Without control it is the program's. Its terminal shows what it gets.
    desk.types(b"\x1b[<0;5;2M\x1b[<0;5;2m");
    desk.shows("[<0;5;1m");
    desk.types(b"\x1b[<16;1;2M\x1b[<48;3;2M\x1b[<16;3;2m");
    copies(&desk, 1, "b25l");
    let screen = desk.screen().join("\n");
    assert!(!screen.contains("[<16;"), "{screen}");
    desk.types(b"\x03");
    desk.detaches();
}

#[test]
fn a_search_goes_from_hit_to_hit() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    // The line that is typed has none of the words.
    desk.runs("clear; printf 'o%s\\n' ne wt ne; echo $((1+1))end", "2end");
    desk.types(b"\x01[?one\r");
    desk.shows("?one 2/2");
    desk.types(b"n");
    desk.shows("?one 1/2");
    desk.types(b"N");
    desk.shows("?one 2/2");
    desk.types(b"/none such\r");
    desk.shows("/none such: no match");
    desk.types(b"/owt\ry");
    copies(&desk, 1, "b3d0");
    desk.detaches();
}

/// The hit is in lines that are not here when the search begins.
#[test]
fn a_search_looks_in_older_lines() {
    let server = server();
    with_sh(&server);
    let mut desk = Desk::new(&server, "work");
    desk.runs(
        "clear; echo $((1+1))needle; seq 1 12000; echo $((40+2))end",
        "42end",
    );
    desk.detaches();
    drop(desk);

    let mut desk = Desk::new(&server, "work");
    desk.shows("42end");
    desk.types(b"\x01[?2needle\r");
    desk.shows("?2needle 1/1");
    desk.until("the hit", |screen| {
        screen.iter().any(|line| line.trim_end() == "2needle")
    });
    desk.types(b"y");
    copies(&desk, 1, "Mm5lZWRsZQ==");
    desk.detaches();
}
