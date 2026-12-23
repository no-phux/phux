//! What a resize does to a shell's prompt, as written and after a snapshot carried it here.
//! Both engines phux builds on have to agree.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

use libghostty_vt::Terminal;
use libghostty_vt::point::{Coordinate, Point};
use libghostty_vt::screen::RowSemanticPrompt;
use libghostty_vt::snapshot::Decoder;

const PROMPT: &str = "\x1b]133;A\x1b\\$ \x1b]133;B\x1b\\";
const ROWS: u16 = 6;

fn written(cols: u16, text: &str) -> Terminal<'static> {
    let mut terminal = Terminal::new(cols, ROWS).expect("terminal");
    terminal.vt_write(text.as_bytes());
    terminal
}

fn carried(terminal: &mut Terminal<'_>) -> Terminal<'static> {
    let mut bytes = Vec::new();
    terminal.encode_snapshot(&mut bytes).expect("encode");
    let decoder = Decoder::new_buf(&bytes).expect("decoder");
    decoder.decode().expect("decode")
}

/// The text of each visible row, blank ones at the end left out.
fn rows(terminal: &Terminal<'_>, cols: u16) -> Vec<String> {
    let row = |y| {
        let mut row = String::new();
        for x in 0..cols {
            let mut text = [' '; 8];
            let cell = terminal.grid_ref(Point::Active(Coordinate { x, y }));
            let len = cell.unwrap().graphemes(&mut text).unwrap();
            row.extend(&text[..len.max(1)]);
        }
        row.trim_end().to_owned()
    };
    let mut rows: Vec<String> = (0..u32::from(ROWS)).map(row).collect();
    rows.truncate(
        rows.iter()
            .rposition(|r| !r.is_empty())
            .map_or(0, |i| i + 1),
    );
    rows
}

fn prompts(terminal: &Terminal<'_>) -> Vec<RowSemanticPrompt> {
    let row = |y| {
        let cell = terminal.grid_ref(Point::Active(Coordinate { x: 0, y }));
        cell.unwrap().row().unwrap().semantic_prompt().unwrap()
    };
    (0..u32::from(ROWS)).map(row).collect()
}

/// The rows of `text` after 10 columns became 20, when it was written here and when carried here.
fn widened(text: &str) -> [Vec<String>; 2] {
    let mut here = written(10, text);
    let there = carried(&mut here);
    [here, there].map(|mut terminal| {
        terminal.resize(20, ROWS, 8, 16).expect("resize");
        rows(&terminal, 20)
    })
}

#[test]
fn a_prompt_stays_unless_its_shell_draws_it_again() {
    let kept = widened(&format!("out\r\n{PROMPT}ls"));
    assert_eq!(kept, [["out", "$ ls"]; 2]);
    for redraw in ["1", "last"] {
        let text = format!("out\r\n\x1b]133;A;redraw={redraw}\x1b\\$ \x1b]133;B\x1b\\ls");
        assert_eq!(widened(&text), [["out"]; 2], "redraw={redraw}");
    }
}

/// zsh writes a mark and enough blanks to get to an empty row, then starts its prompt there.
#[test]
fn a_prompt_after_unfinished_output_keeps_its_own_line() {
    let text = format!("out%{}\r \r{PROMPT}ls", " ".repeat(9));
    assert_eq!(widened(&text), [["out%", "$ ls"]; 2]);
}

#[test]
fn a_snapshot_keeps_which_rows_are_prompts() {
    use RowSemanticPrompt::{Continuation, None, Prompt};
    let text = format!("{PROMPT}echo abcdef\r\n\x1b]133;C\x1b\\one\r\n\x1b]133;D\x1b\\{PROMPT}");
    let mut here = written(10, &text);
    let expected = [Prompt, Continuation, None, Prompt, None, None];
    assert_eq!(prompts(&here), expected);
    assert_eq!(prompts(&carried(&mut here)), expected);
}
