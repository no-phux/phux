//! What a resize does to a shell's prompt, as written and after a snapshot carried it here.
//! Both engines phux builds on have to agree.

#![allow(clippy::expect_used, clippy::unwrap_used, reason = "tests")]

use libghostty_vt::Terminal;
use libghostty_vt::fmt::Format;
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

/// The command typed at the cell, across the rows it wraps over.
fn typed_at(terminal: &Terminal<'_>, x: u16, y: u32) -> String {
    let cell = terminal.grid_ref(Point::Active(Coordinate { x, y }));
    let line = terminal.select_line(cell.unwrap());
    let command = line.with_semantic_prompt_boundary(true).finish();
    let mut text = phux_vt::selection_formatter(terminal, command.unwrap().unwrap()).unwrap();
    text.set_format(Format::Plain).unwrap();
    text.set_trim(true).unwrap().set_unwrap(true).unwrap();
    String::from_utf8(text.format_alloc(None).unwrap().to_vec()).unwrap()
}

/// The wide character does not fit in the last column, so a blank stays there.
#[test]
fn a_command_is_whole_where_a_wide_character_wrapped() {
    let mut here = written(10, &format!("{PROMPT}echo ab日本"));
    let there = carried(&mut here);
    for terminal in [here, there] {
        assert_eq!(rows(&terminal, 10), ["$ echo ab", "日 本"]);
        for (x, y) in [(3, 0), (2, 1)] {
            assert_eq!(typed_at(&terminal, x, y), "echo ab日本", "from {x},{y}");
        }
    }
}

/// What bash writes with Ghostty's integration when its window gets narrower. It goes up as many
/// rows as the line had, so those rows have to be there still.
#[test]
fn bash_draws_a_half_typed_command_again_in_its_place() {
    let start = "\x1b]133;A;redraw=last;cl=line\x1b\\";
    let line = "\x1b]133;P;k=i\x1b\\~/work $ \x1b]133;B\x1b\\echo one two three four";
    let mut terminal = written(20, &format!("a line of output\r\n{start}{line}"));
    assert_eq!(
        rows(&terminal, 20)[1..],
        ["~/work $ echo one tw", "o three four"]
    );
    terminal.resize(12, ROWS, 8, 16).expect("resize");
    terminal.vt_write(format!("\r\x1b[K\r\x1b[A\x1b[K\r{line}").as_bytes());
    let seen = rows(&terminal, 12);
    let drawn = ["~/work $ ech", "o one two th", "ree four"];
    assert!(seen.ends_with(&drawn.map(str::to_owned)), "{seen:?}");
    assert_eq!(seen.iter().filter(|row| row.contains('$')).count(), 1);
    assert!(seen.contains(&"tput".to_owned()), "{seen:?}");
}
