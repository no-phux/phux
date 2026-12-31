//! A replay has the marks of the shell, so whoever attaches later can go to a
//! command that ran before.

use libghostty_vt::screen::{CellSemanticContent, RowSemanticPrompt};

use super::*;

const PROMPT: &str = "\x1b]133;A\x07\x1b[32m~\u{4f60}\x1b[0m $ \x1b]133;B\x07";

/// Whether a prompt starts on each row, and what was typed on it.
fn marked(t: &GhosttyTerminal<'_>) -> Result<Vec<(bool, String)>, SynthesisError> {
    let row = |y: u32| {
        let mut typed = String::new();
        let mut starts = false;
        for x in 0..t.cols()? {
            let at = t.grid_ref(Point::Screen(PointCoordinate { x, y }))?;
            starts |= at.row()?.semantic_prompt()? == RowSemanticPrompt::Prompt;
            if at.cell()?.semantic_content()? == CellSemanticContent::Input {
                let mut glyph = ['\0'; 4];
                let len = at.graphemes(&mut glyph)?;
                typed.extend(&glyph[..len]);
            }
        }
        Ok((starts, typed.trim_end().to_owned()))
    };
    (0..u32::try_from(t.total_rows()?).unwrap_or(u32::MAX))
        .map(row)
        .collect()
}

#[test]
fn a_replay_keeps_the_marks_of_prompts_and_commands() -> Result<(), SynthesisError> {
    let ran = |typed: &str, printed: &str| {
        format!("{PROMPT}{typed}\r\n\x1b]133;C\x07{printed}\x1b]133;D;0\x07")
    };
    let before = [
        ran("ls", "a\r\n\r\nb\r\n"),
        ran("true", ""),
        ran(
            "echo one two three four five",
            "\x1b[44mone\x1b[K\x1b[0m\r\n",
        ),
        ran("seq 5", "1\r\n2\r\n3\r\n4\r\n5\r\n"),
    ]
    .concat();
    // At a prompt, in the middle of a command, and while one runs.
    for (now, then) in [
        (PROMPT.to_owned(), "make\r\n"),
        (format!("{PROMPT}ma"), "ke\r\n"),
        (format!("{PROMPT}make\r\n\x1b]133;C\x07"), "cc\r\n"),
    ] {
        let mut source = fresh(20, 6);
        source.vt_write(format!("plain\r\n{before}{now}").as_bytes());
        let snap = SnapshotSynthesizer::new()?.synthesize_with_scrollback(&source, Some(0))?;
        let mut copy = fresh(snap.cols, snap.rows);
        copy.vt_write(&snap.scrollback);
        copy.vt_write(&snap.bytes);
        assert_eq!(marked(&copy)?, marked(&source)?, "{now:?}");
        assert_eq!(render_grid(&copy), render_grid(&source), "{now:?}");
        for terminal in [&mut source, &mut copy] {
            terminal.vt_write(then.as_bytes());
        }
        assert_eq!(marked(&copy)?, marked(&source)?, "{now:?}, then {then:?}");
    }
    Ok(())
}

#[test]
fn a_replay_without_prompts_has_no_marks() -> Result<(), SynthesisError> {
    let mut source = fresh(20, 3);
    source.vt_write(b"one\r\ntwo\r\nthree\r\nfour\r\nfive");
    let snap = SnapshotSynthesizer::new()?.synthesize_with_scrollback(&source, Some(0))?;
    for bytes in [&snap.scrollback, &snap.bytes] {
        assert!(!bytes.windows(4).any(|four| four == b"133;"));
    }
    Ok(())
}
