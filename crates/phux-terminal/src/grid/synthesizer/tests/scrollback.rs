use super::*;
use libghostty_vt::{color::PaletteIndex, screen::CellContentTag, style::StyleColor};

/// A scrollback-bearing snapshot applied as the client does reconstructs
/// both the viewport and every history row.
#[test]
fn scrollback_snapshot_round_trips_history_and_viewport() {
    // 4-row grid; 10 numbered lines push 6 into history (10 - 4 visible).
    let mut source = fresh(20, 4);
    for i in 1..=10 {
        source.vt_write(format!("line{i}\r\n").as_bytes());
    }
    // After the trailing CRLF the cursor sits on a fresh blank row, so the
    // viewport is [line8, line9, line10, ""] and history holds line1..=7.
    let synth = SnapshotSynthesizer::new().expect("synth");
    let snap = synth
        .synthesize_with_scrollback(&source, Some(SCROLLBACK_ALL))
        .expect("synthesize_with_scrollback");
    assert!(
        !snap.scrollback.is_empty(),
        "history present ⇒ scrollback-priming bytes emitted"
    );

    // Replay onto a fresh client terminal, wire order: scrollback, viewport.
    let mut client = fresh(20, 4);
    client.vt_write(&snap.scrollback);
    client.vt_write(&snap.bytes);

    // Viewport matches.
    assert_eq!(render_grid(&client), render_grid(&source));

    // History matches, row for row, with nothing dropped.
    let mut sb_synth = SnapshotSynthesizer::new().expect("synth2");
    let source_hist = sb_synth
        .screen_state_with_scrollback(&source, 0, Some(SCROLLBACK_ALL), false)
        .expect("source history")
        .scrollback;
    let client_hist = sb_synth
        .screen_state_with_scrollback(&client, 0, Some(SCROLLBACK_ALL), false)
        .expect("client history")
        .scrollback;
    assert_eq!(
        client_hist, source_hist,
        "reconstructed history must equal the source's retained rows"
    );
    assert!(
        source_hist.iter().any(|l| l == "line7"),
        "sanity: line7 is the most-recent history row and must survive"
    );
}

#[test]
fn a_snapshot_says_whether_it_leaves_out_history() -> Result<(), SynthesisError> {
    let mut source = fresh(20, 4);
    let synth = SnapshotSynthesizer::new()?;
    let leaves_out = |source: &GhosttyTerminal<'_>, scrollback| {
        let snap = synth.synthesize_with_scrollback(source, scrollback)?;
        Ok::<_, SynthesisError>(snap.leaves_out)
    };
    for scrollback in [None, Some(SCROLLBACK_ALL), Some(1)] {
        assert!(!leaves_out(&source, scrollback)?, "none of {scrollback:?}");
    }
    source.vt_write(&b"line\r\n".repeat(10));
    assert_eq!(source.scrollback_rows()?, 7);
    for (scrollback, says) in [
        (None, true),
        (Some(6), true),
        (Some(7), false),
        (Some(8), false),
        (Some(SCROLLBACK_ALL), false),
    ] {
        assert_eq!(leaves_out(&source, scrollback)?, says, "{scrollback:?}");
    }
    Ok(())
}

#[test]
fn scrollback_snapshot_preserves_erased_cell_backgrounds() {
    let mut source = fresh(8, 2);
    source.vt_write(b"X\x1b[42m\x1b[K\x1b[0m\r\n\x1b[48;2;1;2;3m\x1b[K\x1b[0m\r\nY\r\nZ");
    assert_eq!(source.scrollback_rows().expect("source history"), 2);

    let synth = SnapshotSynthesizer::new().expect("synth");
    let snap = synth
        .synthesize_with_scrollback(&source, Some(SCROLLBACK_ALL))
        .expect("synthesize_with_scrollback");
    let mut client = fresh(8, 2);
    client.vt_write(&snap.scrollback);
    client.vt_write(&snap.bytes);
    assert_eq!(client.scrollback_rows().expect("client history"), 2);
    assert_eq!(render_grid(&client), render_grid(&source));

    for (y, start, tag, color) in [
        (
            0,
            1,
            CellContentTag::BgColorPalette,
            StyleColor::Palette(PaletteIndex(2)),
        ),
        (
            1,
            0,
            CellContentTag::BgColorRgb,
            StyleColor::Rgb(RgbColor { r: 1, g: 2, b: 3 }),
        ),
    ] {
        for x in start..8 {
            let point = Point::History(PointCoordinate { x, y });
            let original = source
                .grid_ref(point)
                .expect("source cell")
                .cell()
                .expect("cell");
            assert_eq!(original.content_tag().expect("tag"), tag, "({x}, {y})");
<<<<<<< HEAD
            let replay = client.grid_ref(point).expect("replayed cell");
            let cell = replay.cell().expect("cell");
            assert_eq!(cell.content_tag().expect("tag"), tag, "({x}, {y})");
            let erased = match tag {
                CellContentTag::BgColorPalette => {
                    StyleColor::Palette(cell.bg_color_palette().expect("palette"))
                }
                _ => StyleColor::Rgb(cell.bg_rgb_color().expect("rgb")),
            };
            assert_eq!(erased, color, "({x}, {y})");
||||||| bc7a24c38
            let replay = client.grid_ref(point).expect("replayed cell");
            assert_eq!(replay.style().expect("style").bg_color, color, "({x}, {y})");
=======
            let cell = client
                .grid_ref(point)
                .and_then(|replay| replay.cell())
                .expect("replayed cell");
            assert_eq!(cell.content_tag().ok(), Some(tag), "({x}, {y})");
            let erased = match tag {
                CellContentTag::BgColorPalette => cell.bg_color_palette().map(StyleColor::Palette),
                _ => cell.bg_rgb_color().map(StyleColor::Rgb),
            };
            assert_eq!(erased.ok(), Some(color), "({x}, {y})");
>>>>>>> origin/BLOOD
        }
    }
}

/// A bounded request keeps only the most-recent `n` history rows.
#[test]
fn scrollback_snapshot_honors_bounded_limit() {
    let mut source = fresh(20, 4);
    for i in 1..=10 {
        source.vt_write(format!("line{i}\r\n").as_bytes());
    }
    let synth = SnapshotSynthesizer::new().expect("synth");
    let snap = synth
        .synthesize_with_scrollback(&source, Some(2))
        .expect("synthesize_with_scrollback");

    let mut client = fresh(20, 4);
    client.vt_write(&snap.scrollback);
    client.vt_write(&snap.bytes);

    let mut sb_synth = SnapshotSynthesizer::new().expect("synth2");
    let client_hist = sb_synth
        .screen_state_with_scrollback(&client, 0, Some(SCROLLBACK_ALL), false)
        .expect("client history")
        .scrollback;
    // Exactly the 2 most-recent history rows (line6, line7), no more.
    assert_eq!(client_hist, vec!["line6".to_owned(), "line7".to_owned()]);
    assert_eq!(render_grid(&client), render_grid(&source));
}
