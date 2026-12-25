//! A grid that is saved and restored, as an upgrade in place does, goes on
//! as the original would: an empty cell does not come back as text, which a
//! resize would wrap onto rows of its own.

use libghostty_vt::{screen::CellContentTag, style::StyleColor};

use super::super::differential_tests::{GEOMETRIES, Rng, random_vt};
use super::*;

/// One cell: its glyph (none when empty) and its style.
type Drawn = (String, Style);

fn restored(source: &GhosttyTerminal<'_>) -> Result<GhosttyTerminal<'static>, SynthesisError> {
    let snap = SnapshotSynthesizer::new()?.synthesize_with_scrollback(source, Some(0))?;
    let mut copy = fresh(snap.cols, snap.rows);
    copy.vt_write(&snap.scrollback);
    copy.vt_write(&snap.bytes);
    Ok(copy)
}

/// Every history row, then every row on the screen.
fn drawn(t: &GhosttyTerminal<'_>) -> Result<Vec<Vec<Drawn>>, SynthesisError> {
    let at = |point: fn(PointCoordinate) -> Point, y: u32| -> Result<Vec<Drawn>, SynthesisError> {
        (0..t.cols()?)
            .map(|x| {
                let cell = t.grid_ref(point(PointCoordinate { x, y }))?;
                let raw = cell.cell()?;
                let mut style = cell.style()?;
                match raw.content_tag()? {
                    CellContentTag::BgColorPalette => {
                        style.bg_color = StyleColor::Palette(raw.bg_color_palette()?);
                    }
                    CellContentTag::BgColorRgb => {
                        style.bg_color = StyleColor::Rgb(raw.bg_rgb_color()?);
                    }
                    CellContentTag::Codepoint | CellContentTag::CodepointGrapheme => {}
                }
                let mut buffer = [char::from(0_u8); GRAPHEME_INLINE];
                let len = if raw.has_text()? {
                    cell.graphemes(&mut buffer)?
                } else {
                    0
                };
                Ok((buffer[..len].iter().collect(), style))
            })
            .collect()
    };
    let history = u32::try_from(t.scrollback_rows()?).unwrap_or(u32::MAX);
    let mut rows = Vec::new();
    for y in 0..history {
        rows.push(at(Point::History, y)?);
    }
    for y in 0..u32::from(t.rows()?) {
        rows.push(at(Point::Active, y)?);
    }
    Ok(rows)
}

/// What a person sees: an empty cell and a space look the same.
fn seen(t: &GhosttyTerminal<'_>) -> Result<Vec<Vec<Drawn>>, SynthesisError> {
    let mut rows = drawn(t)?;
    for (glyph, _) in rows.iter_mut().flatten() {
        if glyph.is_empty() {
            glyph.push(' ');
        }
    }
    Ok(rows)
}

fn text(rows: &[Vec<Drawn>]) -> Vec<String> {
    let row = |row: &Vec<Drawn>| row.iter().map(|(glyph, _)| glyph.as_str()).collect();
    rows.iter().map(row).collect()
}

<<<<<<< HEAD
fn assert_same(source: &GhosttyTerminal<'_>, copy: &GhosttyTerminal<'_>, context: &str) {
    let (want, got) = (
        seen(source).expect("the source"),
        seen(copy).expect("the copy"),
    );
    assert_eq!(text(&got), text(&want), "{context}: text");
    for (y, (got, want)) in got.iter().zip(&want).enumerate() {
        assert_eq!(got, want, "{context}: style of row {y}");
    }
    let cursor = |t: &GhosttyTerminal<'_>| (t.cursor_x().ok(), t.cursor_y().ok());
    let screen = text(&want);
    assert_eq!(
        cursor(copy),
        cursor(source),
        "{context}: cursor in {screen:#?}"
    );
}

const CASES: [(&str, &str); 14] = [
    (
        "a prompt below lines",
        "sh$ echo one two three\r\none two three\r\nsh$ ",
    ),
    ("a cursor beyond the text", "ab\x1b[1;9H"),
    ("a cursor below the text", "ab\r\ncd\x1b[5;7H"),
    ("a row that is full", "abcdefghijkl\r\nxy"),
    ("a row that wraps", "abcdefghijklmnop\r\nxy"),
    (
        "a wide glyph at the edge",
        "abcdefghij\u{4f60}\r\nabcdefghijk\u{4f60}z",
    ),
    ("columns with gaps", "a\x1b[8Gb\r\n\x1b[5Gc"),
    (
        "a background to the edge",
        "\x1b[44mvim\x1b[K\r\n\x1b[42m  \x1b[K\x1b[0m\r\n~",
    ),
    (
        "backgrounds side by side",
        "ab\x1b[44m\x1b[K\x1b[1;5H\x1b[42m\x1b[K\x1b[1;9H\x1b[0m\x1b[K",
    ),
    (
        "an empty row that a line runs on into",
        "abcdefghijklm\x1b[2;1H\x1b[X\r\nx",
    ),
    ("a background in the middle", "ab\x1b[44m   \x1b[0m   \r\nx"),
    (
        "the alternate screen",
        "shell\x1b[?1049h\x1b[H\x1b[7mtop\x1b[K\x1b[0m\r\nrow",
    ),
    (
        "lines in the history",
        "one\r\ntwo two two two two\r\nthree\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9",
    ),
    (
        "marks of a prompt",
        "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07a b\r\n\x1b]133;D\x07",
    ),
];

const SIZES: [(u16, u16); 6] = [(6, 6), (9, 6), (20, 8), (12, 3), (24, 12), (12, 6)];

#[test]
fn a_restored_grid_resizes_as_the_original() -> Result<(), SynthesisError> {
    for (name, bytes) in CASES {
        let mut source = fresh(12, 6);
        source.vt_write(bytes.as_bytes());
        let mut copy = restored(&source)?;
        assert_same(&source, &copy, name);
        for (cols, rows) in SIZES {
            source.resize(cols, rows, 8, 16)?;
            copy.resize(cols, rows, 8, 16)?;
            assert_same(&source, &copy, &format!("{name}, then {cols}x{rows}"));
        }
    }
    Ok(())
}

/// Only what is empty stays empty: spaces that a program wrote are text.
#[test]
fn written_spaces_come_back_as_spaces_and_empty_cells_as_empty() -> Result<(), SynthesisError> {
    let mut source = fresh(8, 3);
    source.vt_write(b"ab  \r\n\r\nc");
    let mut by_diff = fresh(8, 3);
    let diff = SnapshotSynthesizer::new()?
        .synthesize_against_reference(&source, &mut ConsumerReference::new())?;
    by_diff.vt_write(&diff.bytes);
    for (way, copy) in [("snapshot", restored(&source)?), ("diff", by_diff)] {
        assert_eq!(text(&drawn(&copy)?), ["ab  ", "", "c"], "{way}");
    }
    Ok(())
}

/// Whether a replay can say all that the grid holds. It cannot say that a row
/// runs on although its end was erased later, or the reverse, nor that the cursor waits past
/// the edge, and it carries no autowrap mode.
fn can_be_told(t: &mut GhosttyTerminal<'_>) -> Result<bool, SynthesisError> {
    if t.active_screen()? != Screen::Primary || t.mode(Mode::ALT_SCREEN_SAVE)? {
        return Ok(false);
    }
    t.vt_write(b"\x1b[?47l\x1b[?1047l\x1b[?7h");
    let cursor = format!("\x1b[{};{}H", t.cursor_y()? + 1, t.cursor_x()? + 1);
    t.vt_write(cursor.as_bytes());
    let last = t.cols()? - 1;
    let mut above = false;
    let history = u32::try_from(t.scrollback_rows()?).unwrap_or(u32::MAX);
    for y in 0..history + u32::from(t.rows()?) {
        let cell = t.grid_ref(Point::Screen(PointCoordinate { x: last, y }))?;
        let filled = cell.cell()?.has_text()? || cell.cell()?.wide()? != CellWide::Narrow;
        let row = cell.row()?;
        if row.is_wrapped()? && !filled || row.is_wrap_continuation()? != above {
            return Ok(false);
        }
        above = row.is_wrapped()?;
    }
    Ok(true)
}

/// The text down to the last row that has any.
fn text_rows(t: &GhosttyTerminal<'_>) -> Result<Vec<String>, SynthesisError> {
    let mut rows = text(&seen(t)?);
    while rows.last().is_some_and(|row| row.trim().is_empty()) {
        rows.pop();
    }
    Ok(rows)
}

/// Random output, saved and restored, then random sizes for both. The two
/// grids are equal in all that shows. After a resize only the text is: how
/// many blank rows the engine keeps below it, and with them the cursor's row,
/// also hangs on what no replay carries, such as a saved cursor.
#[test]
fn a_restored_grid_resizes_as_the_original_after_any_output() -> Result<(), SynthesisError> {
    let mut told = 0;
    for (cols, rows) in GEOMETRIES {
        for seed in 0..200 {
            let mut rng = Rng::new(seed ^ (u64::from(cols) << 32) ^ u64::from(rows));
            let mut source = fresh(cols, rows);
            for _ in 0..=rng.below(40) {
                source.vt_write(&random_vt(&mut rng, cols, rows));
            }
            if !can_be_told(&mut source)? {
                continue;
            }
            told += 1;
            let mut copy = restored(&source)?;
            assert_same(&source, &copy, &format!("seed {seed} {cols}x{rows}"));
||||||| bc7a24c38
=======
fn assert_same(
    source: &GhosttyTerminal<'_>,
    copy: &GhosttyTerminal<'_>,
    context: &str,
) -> Result<(), SynthesisError> {
    let (want, got) = (seen(source)?, seen(copy)?);
    assert_eq!(text(&got), text(&want), "{context}: text");
    for (y, (got, want)) in got.iter().zip(&want).enumerate() {
        assert_eq!(got, want, "{context}: style of row {y}");
    }
    let cursor = |t: &GhosttyTerminal<'_>| (t.cursor_x().ok(), t.cursor_y().ok());
    let screen = text(&want);
    assert_eq!(
        cursor(copy),
        cursor(source),
        "{context}: cursor in {screen:#?}"
    );
    Ok(())
}

const CASES: [(&str, &str); 14] = [
    (
        "a prompt below lines",
        "sh$ echo one two three\r\none two three\r\nsh$ ",
    ),
    ("a cursor beyond the text", "ab\x1b[1;9H"),
    ("a cursor below the text", "ab\r\ncd\x1b[5;7H"),
    ("a row that is full", "abcdefghijkl\r\nxy"),
    ("a row that wraps", "abcdefghijklmnop\r\nxy"),
    (
        "a wide glyph at the edge",
        "abcdefghij\u{4f60}\r\nabcdefghijk\u{4f60}z",
    ),
    ("columns with gaps", "a\x1b[8Gb\r\n\x1b[5Gc"),
    (
        "a background to the edge",
        "\x1b[44mvim\x1b[K\r\n\x1b[42m  \x1b[K\x1b[0m\r\n~",
    ),
    (
        "backgrounds side by side",
        "ab\x1b[44m\x1b[K\x1b[1;5H\x1b[42m\x1b[K\x1b[1;9H\x1b[0m\x1b[K",
    ),
    (
        "an empty row that a line runs on into",
        "abcdefghijklm\x1b[2;1H\x1b[X\r\nx",
    ),
    ("a background in the middle", "ab\x1b[44m   \x1b[0m   \r\nx"),
    (
        "the alternate screen",
        "shell\x1b[?1049h\x1b[H\x1b[7mtop\x1b[K\x1b[0m\r\nrow",
    ),
    (
        "lines in the history",
        "one\r\ntwo two two two two\r\nthree\r\n4\r\n5\r\n6\r\n7\r\n8\r\n9",
    ),
    (
        "marks of a prompt",
        "\x1b]133;A\x07$ \x1b]133;B\x07ls\r\n\x1b]133;C\x07a b\r\n\x1b]133;D\x07",
    ),
];

const SIZES: [(u16, u16); 6] = [(6, 6), (9, 6), (20, 8), (12, 3), (24, 12), (12, 6)];

#[test]
fn a_restored_grid_resizes_as_the_original() -> Result<(), SynthesisError> {
    for (name, bytes) in CASES {
        let mut source = fresh(12, 6);
        source.vt_write(bytes.as_bytes());
        let mut copy = restored(&source)?;
        assert_same(&source, &copy, name)?;
        for (cols, rows) in SIZES {
            source.resize(cols, rows, 8, 16)?;
            copy.resize(cols, rows, 8, 16)?;
            assert_same(&source, &copy, &format!("{name}, then {cols}x{rows}"))?;
        }
    }
    Ok(())
}

/// Only what is empty stays empty: spaces that a program wrote are text.
#[test]
fn written_spaces_come_back_as_spaces_and_empty_cells_as_empty() -> Result<(), SynthesisError> {
    let mut source = fresh(8, 3);
    source.vt_write(b"ab  \r\n\r\nc");
    let mut by_diff = fresh(8, 3);
    let diff = SnapshotSynthesizer::new()?
        .synthesize_against_reference(&source, &mut ConsumerReference::new())?;
    by_diff.vt_write(&diff.bytes);
    for (way, copy) in [("snapshot", restored(&source)?), ("diff", by_diff)] {
        assert_eq!(text(&drawn(&copy)?), ["ab  ", "", "c"], "{way}");
    }
    Ok(())
}

/// Whether a replay can say all that the grid holds. It cannot say that a row
/// runs on although its end was erased later, or the reverse, nor that the cursor waits past
/// the edge, and it carries no autowrap mode.
fn can_be_told(t: &mut GhosttyTerminal<'_>) -> Result<bool, SynthesisError> {
    if t.active_screen()? != Screen::Primary || t.mode(Mode::ALT_SCREEN_SAVE)? {
        return Ok(false);
    }
    t.vt_write(b"\x1b[?47l\x1b[?1047l\x1b[?7h");
    let cursor = format!("\x1b[{};{}H", t.cursor_y()? + 1, t.cursor_x()? + 1);
    t.vt_write(cursor.as_bytes());
    let last = t.cols()? - 1;
    let mut above = false;
    let history = u32::try_from(t.scrollback_rows()?).unwrap_or(u32::MAX);
    for y in 0..history + u32::from(t.rows()?) {
        let cell = t.grid_ref(Point::Screen(PointCoordinate { x: last, y }))?;
        let filled = cell.cell()?.has_text()? || cell.cell()?.wide()? != CellWide::Narrow;
        let row = cell.row()?;
        if row.is_wrapped()? && !filled || row.is_wrap_continuation()? != above {
            return Ok(false);
        }
        above = row.is_wrapped()?;
    }
    Ok(true)
}

/// The text down to the last row that has any.
fn text_rows(t: &GhosttyTerminal<'_>) -> Result<Vec<String>, SynthesisError> {
    let mut rows = text(&seen(t)?);
    while rows.last().is_some_and(|row| row.trim().is_empty()) {
        rows.pop();
    }
    Ok(rows)
}

/// Random output, saved and restored, then random sizes for both. The two
/// grids are equal in all that shows. After a resize only the text is: how
/// many blank rows the engine keeps below it, and with them the cursor's row,
/// also hangs on what no replay carries, such as a saved cursor.
#[test]
fn a_restored_grid_resizes_as_the_original_after_any_output() -> Result<(), SynthesisError> {
    let mut told = 0;
    for (cols, rows) in GEOMETRIES {
        for seed in 0..200 {
            let mut rng = Rng::new(seed ^ (u64::from(cols) << 32) ^ u64::from(rows));
            let mut source = fresh(cols, rows);
            for _ in 0..=rng.below(40) {
                source.vt_write(&random_vt(&mut rng, cols, rows));
            }
            if !can_be_told(&mut source)? {
                continue;
            }
            told += 1;
            let mut copy = restored(&source)?;
            assert_same(&source, &copy, &format!("seed {seed} {cols}x{rows}"))?;
>>>>>>> origin/BLOOD
            for step in 0..4 {
                let any = |rng: &mut Rng, n: u16| {
                    u16::try_from(rng.below(usize::from(n) * 2) + 2).unwrap_or(n)
                };
                let (to_cols, to_rows) = (any(&mut rng, cols), any(&mut rng, rows));
                source.resize(to_cols, to_rows, 8, 16)?;
                copy.resize(to_cols, to_rows, 8, 16)?;
                let step = format!("seed {seed} {cols}x{rows} step {step} to {to_cols}x{to_rows}");
                assert_eq!(text_rows(&copy)?, text_rows(&source)?, "{step}");
            }
        }
    }
    assert!(told > 300, "only {told} grids were compared");
    Ok(())
}
