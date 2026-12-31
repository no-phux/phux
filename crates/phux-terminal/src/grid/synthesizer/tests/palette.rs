//! A replay has the colours that a program gave the palette (OSC 4), and only those.

use super::*;

const SET: &[u8] = b"\x1b]4;1;#123456\x07\x1b]4;200;rgb:ab/cd/ef\x07\x1b[31mred";

/// The palette of a client that attached to `source`, and had `before` from an earlier picture.
fn attached(
    source: &GhosttyTerminal<'_>,
    before: &[u8],
) -> Result<GhosttyTerminal<'static>, SynthesisError> {
    let snap = SnapshotSynthesizer::new()?.synthesize_with_scrollback(source, Some(0))?;
    let mut copy = fresh(snap.cols, snap.rows);
    copy.vt_write(before);
    copy.vt_write(&snap.scrollback);
    copy.vt_write(&snap.bytes);
    Ok(copy)
}

#[test]
fn a_replay_keeps_the_palette_that_a_program_set() -> Result<(), SynthesisError> {
    for screen in [&b""[..], b"\x1b[?1049h"] {
        let mut source = fresh(20, 3);
        source.vt_write(screen);
        source.vt_write(SET);
        source.vt_write(b"\x1b]4;3;#010203\x07\x1b]104;3\x07");
        let copy = attached(&source, b"\x1b]4;5;#040506\x07")?;
        let has = copy.color_palette()?.0;
        // Without the 256 colours of each when it fails.
        assert!(has == source.color_palette()?.0, "another palette");
        let red = RgbColor {
            r: 0x12,
            g: 0x34,
            b: 0x56,
        };
        assert_eq!(has[1], red);
        assert_eq!(
            copy.default_color_palette()?.0,
            fresh(1, 1).color_palette()?.0
        );
    }
    Ok(())
}

/// A client's own normal screen stays under a full-screen program, so it reads a picture from there on.
#[test]
fn the_palette_comes_after_the_screen_is_chosen() -> Result<(), SynthesisError> {
    let mut source = fresh(20, 3);
    source.vt_write(b"\x1b[?1049h");
    source.vt_write(SET);
    let bytes = synthesize(&source)?.bytes;
    let text = String::from_utf8_lossy(&bytes);
    let (screen, palette) = (text.find("\x1b[?1049h"), text.find("\x1b]4;1;"));
    assert!(screen.is_some() && screen < palette, "{text:?}");
    Ok(())
}

#[test]
fn a_replay_without_own_colours_sets_none() -> Result<(), SynthesisError> {
    let mut source = fresh(20, 3);
    source.vt_write(b"\x1b[31mred");
    let plain = synthesize(&source)?.bytes;
    assert!(!plain.windows(4).any(|four| four == b"\x1b]4;"));
    // Nor does one whose program took them back.
    source.vt_write(b"\x1b]4;1;#123456\x07\x1b]104\x07");
    assert_eq!(synthesize(&source)?.bytes, plain);
    Ok(())
}

/// A client that was away while the program took its colours back draws on the terminal that it had.
#[test]
fn a_replay_takes_back_the_colours_that_the_pane_no_longer_has() -> Result<(), SynthesisError> {
    for screen in [&b""[..], b"\x1b[?1049h"] {
        let mut source = fresh(20, 3);
        source.vt_write(screen);
        source.vt_write(b"\x1b[31mred");
        let copy = attached(&source, SET)?;
        assert!(
            copy.color_palette()?.0 == copy.default_color_palette()?.0,
            "a colour of the palette stayed"
        );
    }
    Ok(())
}
