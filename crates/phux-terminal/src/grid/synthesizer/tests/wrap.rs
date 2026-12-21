//! A client replaying a snapshot and its diffs marks the same soft wraps as
//! the pane, so copying a wrapped line joins it, as on the native stream.

use super::*;

/// Rows and the rows that continue onto the next. Read through the pane's
/// own synthesizer: a fresh one would drain the dirty bits its ticks use.
fn view<'a>(
    synth: &mut SnapshotSynthesizer<'a>,
    t: &GhosttyTerminal<'a, '_>,
) -> Result<(Vec<String>, Vec<u32>), SynthesisError> {
    let screen = synth.screen_state(t, 0)?;
    let wraps = screen.soft_wrap.map_or_default(|wrap| wrap.lines);
    Ok((screen.lines, wraps))
}

fn mirror_view(t: &GhosttyTerminal<'_, '_>) -> Result<(Vec<String>, Vec<u32>), SynthesisError> {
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
