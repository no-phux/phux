use super::*;
use phux_client_runtime::draw::Face;

fn run(content: &str, lone: bool) -> TextRun<Color> {
    TextRun {
        row: 0,
        col: 2,
        cells: u16::try_from(content.chars().count()).unwrap(),
        text: 0..content.len(),
        face: Face::default(),
        color: Color::WHITE,
        faint: false,
        lone,
    }
}

fn marks<'m>(metrics: &'m Metrics, content: &str, lone: bool) -> Marks<'m> {
    let mut marks = Marks::new(metrics);
    marks.run(content, &run(content, lone));
    marks
}

/// A Kitty Unicode placeholder cell is the image's, never a glyph.
#[test]
fn placeholder_cells_draw_no_text() {
    let m = Metrics::new(13.0, 2.0);
    assert!(marks(&m, "\u{10EEEE}\u{305}\u{305}", true).els.is_empty());
    assert_eq!(marks(&m, "ab\u{10EEEE}\u{10EEEE}cd", false).els.len(), 2);
}

#[test]
fn ascii_stays_one_string_and_others_get_their_own_cells() {
    let m = Metrics::new(13.0, 2.0);
    assert_eq!(marks(&m, "plain text here", false).els.len(), 1);
    assert_eq!(marks(&m, "  ", false).els.len(), 0);
    assert_eq!(marks(&m, "é✓", true).els.len(), 1);
    // A glyph a fallback face draws wider than a cell is its own.
    let wide = "ab\u{2318}cd\u{2318}";
    let fits = fits_cell('\u{2318}', m.style(false, false));
    assert_eq!(marks(&m, wide, false).els.len(), if fits { 1 } else { 4 });
}

/// Words of Cyrillic, Greek or accented Latin the face draws a cell wide
/// are shaped as one run each, as ASCII is, and land on the grid.
#[test]
fn text_the_face_sets_on_the_grid_shapes_as_runs() {
    use super::super::{FAMILIES, FONTS};
    let mono = "JetBrainsMonoNL Nerd Font Mono";
    let _fonts = rune::text::with_fonts(FONTS, (FAMILIES.0, mono));
    let m = Metrics::new(13.0, 2.0);
    let style = m.style(false, false);
    for ch in ['п', 'λ', 'é', '→'] {
        assert!(fits_cell(ch, style), "{ch} is a cell wide in {mono}");
    }
    assert_eq!(marks(&m, "привет мир", false).els.len(), 1, "one run");
    assert_eq!(marks(&m, "café→ok", false).els.len(), 1);
    assert_eq!(
        marks(&m, "αβγ ─ δεζ", false).els.len(),
        2,
        "a drawn line splits"
    );
    // Leading blanks put the first word on its own column.
    assert_eq!(unblanked("  слово ", 2), Some(("слово", 4)));
    assert_eq!(unblanked("\u{a0}é", 0), Some(("é", 1)));
    assert_eq!(unblanked("   ", 0), None);
    // Drawn and missing characters still never shape.
    assert!(!fits_cell('─', style) && !fits_cell('\u{1fb3c}', style));
}

/// A character no face has is boxed, not shaped, and the symbol after it
/// still shapes. The grid owns the missing character's box rather than
/// relying on whichever face the text system uses for `.notdef`.
#[cfg(target_vendor = "apple")]
#[test]
fn a_character_no_face_has_is_boxed_and_never_shaped() {
    let m = Metrics::new(13.0, 2.0);
    let row = marks(&m, "\u{378}⏵", false);
    assert_eq!(row.quads.len(), 4, "a box of four sides");
    assert_eq!(row.els.len(), 1, "only ⏵ is shaped");
    let lone = marks(&m, "\u{FDD0}", true);
    assert_eq!((lone.quads.len(), lone.els.len()), (4, 0));
}

#[test]
fn a_line_across_cells_is_one_rectangle() {
    let m = Metrics::new(13.0, 2.0);
    let single = marks(&m, "────", false);
    assert!(single.els.is_empty());
    assert_eq!(single.quads.len(), 1);
    let (left, _, right, _) = single.quads[0].rect;
    let cell = num::sat_i32((m.cell_w * m.scale).round());
    assert_eq!((left, right), (2 * cell, 6 * cell));
    assert_eq!(marks(&m, "════", false).quads.len(), 2);
}

/// Symbols (including ⏵, which coding agents print in their mode line)
/// draw real glyphs in every offered family, not `.notdef` or `LastResort`.
#[cfg(target_vendor = "apple")]
#[test]
fn symbols_the_chosen_font_lacks_fall_back_to_a_system_face() {
    use super::super::{FAMILIES, FONT_CHOICES, FONTS, mono_family};
    use skrifa::MetadataProvider;

    let _fonts = rune::text::with_families(FAMILIES.0, FAMILIES.1);
    let style = Metrics::new(13.0, 2.0).style(false, false);
    for family in FONT_CHOICES {
        for uncovered_first in [false, true] {
            let mut ts = rune::text::TextSystem::new(FONTS, (FAMILIES.0, &mono_family(family)));
            // Each glyph and its actual face, shaped alone as `Marks::glyph` does.
            let mut shaped = |content: &str| {
                let layout = ts.layout_rich(content, &[], style, 2.0, None);
                let line = layout.lines().next().expect("one line");
                let run = line.runs().next().expect("one run");
                let glyph = run
                    .clusters()
                    .flat_map(rune::text::ClusterView::glyphs)
                    .next()
                    .expect("one glyph");
                (glyph.id, run.font().clone())
            };
            if uncovered_first {
                assert_eq!(shaped("\u{378}").0, 0, "unassigned is .notdef");
            }
            // Misc Technical, Dingbats, Geometric Shapes.
            let symbols = ["⏵", "⏴", "⏎", "✔", "❯", "▶", "◆"].map(|s| (s, shaped(s)));
            // Rune no longer loads LastResort. A valid face can supply `.notdef`
            // here and a real symbol above, so its identity is not a tofu oracle.
            assert_eq!(shaped("\u{378}").0, 0, "unassigned stays .notdef");
            for (symbol, (id, font)) in symbols {
                let face = skrifa::FontRef::from_index(font.blob.data(), font.index)
                    .expect("the shaped face");
                let map = face.charmap();
                let ch = symbol.chars().next().expect("one character");
                assert_ne!(id, 0, "{symbol} in {family:?} is .notdef");
                assert_eq!(
                    map.map(ch).map(skrifa::GlyphId::to_u32),
                    Some(id),
                    "{symbol} in {family:?} must be its face's real glyph"
                );
                assert!(
                    map.map('\u{378}').is_none(),
                    "{symbol} in {family:?} must not use a last-resort face"
                );
            }
        }
    }
}

/// A symbol from a face wider than the cell is set smaller and shows
/// whole, in every family Settings offers; one that fits is untouched.
#[test]
fn a_glyph_wider_than_its_cells_is_set_smaller_to_fit() {
    use super::super::{FAMILIES, FONT_CHOICES, mono_family};
    for family in FONT_CHOICES {
        let _fonts = rune::text::with_families(FAMILIES.0, &mono_family(family));
        let m = Metrics::new(13.0, 2.0);
        let style = m.style(false, false);
        for symbol in ["⌘", "⌥", "⇧", "⌃", "M"] {
            for room in [m.cell_w, m.cell_w / 2.0] {
                let fit = fitted(symbol, style, room);
                let wide = advance(symbol, fit);
                assert!(
                    wide <= room + 0.01,
                    "{symbol} in {family:?}: {wide} > {room}"
                );
            }
        }
        assert_eq!(fitted("é", style, m.cell_w).size, style.size);
    }
}

/// A sextant and an octant no installed face has are drawn, not boxed.
#[test]
fn mosaics_no_face_has_are_drawn() {
    let m = Metrics::new(13.0, 2.0);
    let row = marks(&m, "\u{1fb00}\u{1cd00}", false);
    assert!(row.els.is_empty());
    assert_eq!(row.quads.len(), 2, "one lit sixth and one lit eighth");
}

#[test]
fn a_rounded_corner_is_not_a_fill() {
    let m = Metrics::new(13.0, 2.0);
    let corner = marks(&m, "╭", false);
    assert_eq!((corner.els.len(), corner.quads.len()), (1, 0));
}

/// Right-to-left letters, Arabic numbers and bidi controls never join a
/// shaped run, where bidi reordering would paint them out of the cells the
/// terminal gave them: each keeps its own cell, in every family Settings
/// offers, even one that draws Hebrew a cell wide.
#[test]
fn right_to_left_text_keeps_a_cell_per_character() {
    use super::super::{FAMILIES, FONT_CHOICES, mono_family};
    for ch in ['ש', 'ا', '\u{661}', '\u{202e}', '\u{2067}', '\u{200f}'] {
        assert!(reorders(ch), "{ch:?} reorders");
    }
    for ch in ['a', 'п', 'λ', 'é', '→', ' ', '1'] {
        assert!(!reorders(ch), "{ch:?} stays in order");
    }
    for family in FONT_CHOICES {
        let _fonts = rune::text::with_families(FAMILIES.0, &mono_family(family));
        let m = Metrics::new(13.0, 2.0);
        assert!(!fits_cell('ש', m.style(false, false)), "{family:?}");
        // `ab` and `cd` shape; each of the four Hebrew letters is alone,
        // as a glyph or, in a face without it, a box of four sides.
        let row = marks(&m, "ab שלום cd", false);
        assert_eq!(row.els.len() + row.quads.len() / 4, 6, "{family:?}");
    }
}
