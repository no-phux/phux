//! A client replaying a snapshot and its diffs marks the same soft wraps as
//! the pane, so copying a wrapped line joins it, as on the native stream.

use super::*;
use phux_terminal_api::actor::TextBlock;

/// Rows and the rows that continue onto the next. Read through the pane's
/// own synthesizer: a fresh one would drain the dirty bits its ticks use.
fn view<'a>(
    synth: &mut SnapshotSynthesizer<'a>,
    t: &GhosttyTerminal<'a>,
) -> Result<(Vec<String>, Vec<u32>), SynthesisError> {
    let screen = synth.screen_state(t, 0)?;
    let wraps = screen.soft_wrap.map_or_default(|wrap| wrap.lines);
    Ok((screen.lines, wraps))
}

fn mirror_view(t: &GhosttyTerminal<'_>) -> Result<(Vec<String>, Vec<u32>), SynthesisError> {
    view(&mut SnapshotSynthesizer::new()?, t)
}

/// Plain wraps, a wide glyph pushed past the edge, and a wide glyph ending
/// at it.
const WRAPPING: &[u8] =
    "abcdefghijklmnopqrstuvwxy\r\nshort\r\nabcdefghi\u{4f60}z\r\nabcdefgh\u{4f60}z".as_bytes();

#[test]
fn a_snapshot_marks_every_soft_wrap() -> Result<(), SynthesisError> {
    let mut source = fresh(10, 8);
    source.vt_write(WRAPPING);
    let snap = synthesize(&source)?;
    let mut mirror = fresh(snap.cols, snap.rows);
    mirror.vt_write(&snap.bytes);
    let (lines, wraps) = mirror_view(&source)?;
    assert_eq!(wraps, [0, 1, 4, 6], "the fixture wraps: {lines:?}");
    assert_eq!(mirror_view(&mirror)?, (lines, wraps));
    Ok(())
}

#[test]
fn diffs_set_and_clear_soft_wraps() -> Result<(), SynthesisError> {
    let mut source = fresh(10, 6);
    let mut synth = SnapshotSynthesizer::new()?;
    let mut reference = ConsumerReference::new();
    synth.prime_reference(&source, &mut reference)?;
    let mut mirror = fresh(10, 6);
    for (step, bytes) in [
        ("wrap two lines", WRAPPING),
        // Rows 0 and 1 change but still wrap; row 2 is untouched.
        (
            "rewrite inside wrapped rows",
            b"\x1b[1;3HZZ\x1b[2;9HYY".as_slice(),
        ),
        ("the last glyph of a wrapped row", b"\x1b[1;10HQ"),
        ("unwrap row 1", b"\x1b[2;1H\x1b[K"),
        (
            "wrap a line across the scroll",
            b"\x1b[6;1H0123456789abcdefghijklm",
        ),
        ("a full repaint", b"\x1b[2J\x1b[Hnot wrapped\r\nalso not"),
    ] {
        source.vt_write(bytes);
        let diff = synth.synthesize_against_reference(&source, &mut reference)?;
        mirror.vt_write(&diff.bytes);
        assert_eq!(mirror_view(&mirror)?, view(&mut synth, &source)?, "{step}");
    }
    Ok(())
}

/// A search reads whole lines: wraps joined, trailing blanks gone, each row
/// known by where it begins, and no line cut where two blocks meet.
#[test]
fn text_blocks_join_wraps_and_meet_between_lines() -> Result<(), SynthesisError> {
    let mut source = GhosttyTerminal::new(10, 4)?;
    source.vt_write(b"pad  \x1b[Ktext \r\n\r\n");
    source.vt_write(WRAPPING);
    let block = text_block(&source, &mut RowCount::default(), 0, 0)?;
    assert_eq!(
        block.text,
        "pad  text\n\nabcdefghijklmnopqrstuvwxy\nshort\nabcdefghi\u{4f60}z\nabcdefgh\u{4f60}z\n"
    );
    assert_eq!(block.starts, [0, 10, 11, 21, 31, 37, 43, 52, 57, 68]);
    assert_eq!(block.up, 0);
    assert!(
        text_block(&source, &mut RowCount::default(), 10, 0)?
            .text
            .is_empty()
    );

    let mut long = GhosttyTerminal::new(10, 4)?;
    for n in 0..300 {
        long.vt_write(format!("line {n} is longer than a row\r\n").as_bytes());
    }
    let (mut up, mut seen) = (0, String::new());
    loop {
        let block = text_block(&long, &mut RowCount::default(), up, 0)?;
        if block.starts.is_empty() {
            break;
        }
        up += u32::try_from(block.starts.len()).unwrap_or(u32::MAX);
        seen = block.text + &seen;
    }
    let lines: Vec<&str> = seen.trim_end().split('\n').collect();
    assert_eq!(lines.len(), 300);
    assert_eq!(lines[299], "line 299 is longer than a row");
    Ok(())
}

/// A search leaves the rows where they are: a smaller window loses the blank
/// ones below the cursor first. A page goes on where the one before ended.
#[test]
fn a_search_does_not_push_text_out_of_a_smaller_window() -> Result<(), SynthesisError> {
    let after = |searched: bool| -> Result<_, SynthesisError> {
        let mut source = GhosttyTerminal::new(80, 24)?;
        let mut count = RowCount::default();
        source.vt_write(b"\x1b[H\x1b[2J");
        for n in 1..=40 {
            source.vt_write(format!("{n}\r\n").as_bytes());
        }
        source.resize(200, 60, 8, 16)?;
        let first = searched
            .then(|| text_block(&source, &mut count, 0, 0))
            .transpose()?;
        source.resize(80, 24, 8, 16)?;
        let (lines, _) = mirror_view(&source)?;
        let Some(first) = first else {
            return Ok(lines);
        };
        // From above the row of line 30, as it was before.
        let row = |line: &str| first.text.lines().position(|text| text == line);
        let up = first.starts.len() - row("30").unwrap_or_default();
        let up = u32::try_from(up).unwrap_or(u32::MAX);
        let next = text_block(&source, &mut count, up, first.last)?;
        assert_eq!(next.text.lines().last(), Some("29"));
        Ok(lines)
    };
    assert_eq!(after(true)?, after(false)?);
    Ok(())
}

/// A block begins where the one before ended, though rows were printed in
/// between and a full history lost as many. Once it lost all there were, there
/// is nothing older to read.
#[test]
fn rows_printed_into_a_full_history_are_not_read_twice() -> Result<(), SynthesisError> {
    const KEPT: u32 = 2_000;
    let mut source = GhosttyTerminal::new(20, 4)?;
    source.set_scrollback_max_lines(Some(KEPT as usize))?;
    let print = |source: &mut GhosttyTerminal<'static>, rows: std::ops::Range<u32>| {
        for n in rows {
            source.vt_write(format!("\r\nline {n}").as_bytes());
        }
    };
    let newest = |block: &TextBlock| block.text.lines().last().map(str::to_owned);
    let mut count = RowCount::default();
    print(&mut source, 0..10_000);
    let first = text_block(&source, &mut count, 0, 0)?;
    assert_eq!(newest(&first), Some("line 9999".to_owned()));
    let up = u32::try_from(first.starts.len()).unwrap_or(u32::MAX);

    // Another reader numbers the rows in between.
    print(&mut source, 10_000..10_100);
    text_block(&source, &mut count, 0, 0)?;
    print(&mut source, 10_100..10_300);
    let second = text_block(&source, &mut count, up, first.last)?;
    assert_eq!(newest(&second), Some(format!("line {}", 9_999 - up)));

    print(&mut source, 10_300..20_000);
    let gone = text_block(&source, &mut count, up, first.last)?;
    assert!(gone.text.is_empty(), "{:?}", newest(&gone));
    Ok(())
}
