//! Characters a program protects (`CSI 1 " q`, `ESC V`), as written and after a snapshot carried
//! them. Both engines phux builds on have to agree.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

use libghostty_vt::Terminal;
use libghostty_vt::point::{Coordinate, Point};
use libghostty_vt::snapshot::Decoder;

const COLS: u16 = 12;

fn carried(terminal: &mut Terminal<'_>) -> Terminal<'static> {
    let mut bytes = Vec::new();
    terminal.encode_snapshot(&mut bytes).expect("encode");
    let decoder = Decoder::new_buf(&bytes).expect("decoder");
    decoder.decode().expect("decode")
}

fn first_row(terminal: &Terminal<'_>) -> String {
    let mut row = String::new();
    for x in 0..COLS {
        let mut text = [' '; 8];
        let cell = terminal.grid_ref(Point::Active(Coordinate { x, y: 0 }));
        let len = cell.unwrap().graphemes(&mut text).unwrap();
        row.extend(&text[..len.max(1)]);
    }
    row.trim_end().to_owned()
}

/// The first row after `before` and `after`, with a snapshot between the two or without.
#[track_caller]
fn leaves(before: &str, after: &str, row: &str) {
    let mut here = Terminal::new(COLS, 3).expect("terminal");
    here.vt_write(before.as_bytes());
    let mut there = carried(&mut here);
    for (terminal, how) in [(&mut here, "written here"), (&mut there, "carried here")] {
        terminal.vt_write(after.as_bytes());
        assert_eq!(first_row(terminal), row, "{how}");
    }
}

#[test]
fn a_selective_erase_leaves_protected_cells() {
    let text = "\x1b[1\"qkeep\x1b[0\"qlose";
    leaves(text, "\x1b[?2K", "keep");
    leaves(text, "\x1b[?2J", "keep");
    leaves(text, "\x1b[?1K", "keep");
    leaves(text, "\x1b[2K", "");
}

#[test]
fn plain_erases_leave_what_the_older_kind_protects() {
    let text = "\x1bVkeep\x1bWlose";
    leaves(text, "\x1b[2K", "keep");
    leaves(text, "\x1b[H\x1b[J", "keep");
    leaves(text, "\x1b[3G\x1b[4X", "keep  se");
    leaves(text, "\x1b[!p\x1b[2K", "");
}

#[test]
fn the_kind_of_protection_seen_last_decides() {
    leaves("\x1bVkeep\x1bWlose\x1b[1\"q", "\x1b[2K", "");
    leaves("\x1b[1\"qkeep\x1b[0\"qlose\x1bV", "\x1b[2K", "keep");
}

#[test]
fn the_pen_goes_on_protecting() {
    leaves("lose\x1b[1\"q", "keep\x1b[?2K", "    keep");
    leaves("\x1b[1\"q\x1b7\x1b[0\"qlose", "\x1b8keep\x1b[?2K", "keep");
}

#[test]
fn a_single_shift_counts_for_one_character() {
    leaves("\x1b*0\x1bN", "qq", "\u{2500}q");
    leaves("\x1b+0\x1bO\x1b7", "\x1b8qq", "\u{2500}q");
}
