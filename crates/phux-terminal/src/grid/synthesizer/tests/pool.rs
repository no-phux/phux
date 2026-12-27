//! The pooled render state sees only what changed since its last walk, so a
//! walk through another one must not leave it behind.

use super::*;

#[test]
fn a_projection_after_another_walk_shows_what_is_there() -> Result<(), SynthesisError> {
    type Walk = fn(&SnapshotSynthesizer<'static>, &GhosttyTerminal<'static>) -> Walked;
    type Walked = Result<SnapshotBytes, SynthesisError>;
    let walks: [(&str, Walk); 2] = [
        ("synthesize", |s, t| s.synthesize(t)),
        ("synthesize_with_scrollback", |s, t| {
            s.synthesize_with_scrollback(t, Some(1))
        }),
    ];
    for (name, walk) in walks {
        let mut t = fresh(10, 3);
        t.vt_write(b"\x1b[1mAA");
        let mut synth = SnapshotSynthesizer::new()?;
        synth.screen_state_with_scrollback(&t, 0, None, true)?;
        t.vt_write(b"\x1b[2;1HZZ");
        walk(&synth, &t)?;
        let screen = synth.screen_state_with_scrollback(&t, 0, None, true)?;
        assert_eq!(screen.lines[1], "ZZ", "{name}");
        let styled = screen.cells.unwrap_or_default();
        assert!(
            styled.iter().any(|cell| cell.row == 1),
            "{name}: {styled:?}"
        );
    }
    Ok(())
}
