//! A replay has the colours that a program set (OSC 4, 10, 11 and 12), and only those.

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
    source.vt_write(b"\x1b]11;#040506\x07");
    let bytes = synthesize(&source)?.bytes;
    let text = String::from_utf8_lossy(&bytes);
    assert!(text.find("\x1b[?1049h") < text.find("\x1b]11;"), "{text:?}");
    Ok(())
}

#[test]
fn a_replay_without_own_colours_sets_none() -> Result<(), SynthesisError> {
    let mut source = fresh(20, 3);
    source.vt_write(b"\x1b[31mred");
    let plain = synthesize(&source)?.bytes;
    for set in [&b"\x1b]4;"[..], b"\x1b]10;", b"\x1b]11;", b"\x1b]12;"] {
        assert!(!plain.windows(set.len()).any(|at| at == set));
    }
    // Nor does one whose program took them back.
    source.vt_write(b"\x1b]4;1;#123456\x07\x1b]104\x07");
    source.vt_write(b"\x1b]10;#123456\x07\x1b]11;#123456\x07\x1b]12;#123456\x07");
    source.vt_write(b"\x1b]110\x07\x1b]111\x07\x1b]112\x07");
    assert_eq!(synthesize(&source)?.bytes, plain);
    Ok(())
}

const fn grey(v: u8) -> RgbColor {
    RgbColor { r: v, g: v, b: v }
}

/// Gives `terminal` the theme of a client.
fn themed(terminal: &mut GhosttyTerminal<'_>, light: u8) -> Result<(), SynthesisError> {
    terminal.set_default_fg_color(Some(grey(light)))?;
    terminal.set_default_bg_color(Some(grey(255 - light)))?;
    terminal.set_default_cursor_color(Some(grey(light / 2)))?;
    Ok(())
}

#[test]
fn a_replay_keeps_the_text_background_and_cursor_colours_that_a_program_set()
-> Result<(), SynthesisError> {
    for screen in [&b""[..], b"\x1b[?1049h"] {
        let mut source = fresh(20, 3);
        themed(&mut source, 200)?;
        source.vt_write(screen);
        source.vt_write(b"\x1b]10;#010101\x07\x1b]11;#020202\x07\x1b]12;#030303\x07");
        let mut copy = attached(&source, b"")?;
        themed(&mut copy, 100)?;
        assert_eq!(copy.fg_color()?, Some(grey(1)));
        assert_eq!(copy.bg_color()?, Some(grey(2)));
        assert_eq!(copy.cursor_color()?, Some(grey(3)));
        // Below them the client still has its own theme.
        copy.vt_write(b"\x1b]110\x07\x1b]111\x07\x1b]112\x07");
        assert_eq!(copy.fg_color()?, Some(grey(100)));
        assert_eq!(copy.bg_color()?, Some(grey(155)));
        assert_eq!(copy.cursor_color()?, Some(grey(50)));
    }
    Ok(())
}

/// The pane knows the theme of the client used last, to tell programs. Another client has another.
#[test]
fn a_replay_leaves_a_client_the_theme_it_has() -> Result<(), SynthesisError> {
    let mut source = fresh(20, 3);
    let plain = synthesize(&source)?.bytes;
    themed(&mut source, 200)?;
    assert_eq!(synthesize(&source)?.bytes, plain);
    // Only the background is the program's, and what the client had of others goes.
    source.vt_write(b"\x1b]11;#020202\x07");
    let mut copy = attached(&source, b"\x1b]10;#040404\x07\x1b]12;#040404\x07")?;
    themed(&mut copy, 100)?;
    assert_eq!(copy.fg_color()?, Some(grey(100)));
    assert_eq!(copy.bg_color()?, Some(grey(2)));
    assert_eq!(copy.cursor_color()?, Some(grey(50)));
    Ok(())
}

/// A client that was away while the program took its colours back draws on the terminal that it had.
#[test]
fn a_replay_takes_back_the_colours_that_the_pane_no_longer_has() -> Result<(), SynthesisError> {
    for screen in [&b""[..], b"\x1b[?1049h"] {
        let mut source = fresh(20, 3);
        source.vt_write(screen);
        source.vt_write(b"\x1b[31mred");
        let had = [
            SET,
            b"\x1b]10;#040404\x07\x1b]11;#040404\x07\x1b]12;#040404\x07",
        ]
        .concat();
        let mut copy = fresh(20, 3);
        themed(&mut copy, 100)?;
        copy.vt_write(&had);
        copy.vt_write(&synthesize(&source)?.bytes);
        assert!(
            copy.color_palette()?.0 == copy.default_color_palette()?.0,
            "a colour of the palette stayed"
        );
        assert_eq!(copy.fg_color()?, Some(grey(100)));
        assert_eq!(copy.bg_color()?, Some(grey(155)));
        assert_eq!(copy.cursor_color()?, Some(grey(50)));
    }
    Ok(())
}
