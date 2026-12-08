use super::*;

fn rgb(hex: u32) -> Rgb {
    let [_, r, g, b] = hex.to_be_bytes();
    Rgb { r, g, b }
}

/// Every shipped theme's ANSI colours read on its own background at the
/// ratio, and a colour that already did comes back unchanged.
#[test]
fn every_ansi_colour_reads_on_every_theme() {
    for min in [3.0, INCREASED_CONTRAST] {
        for theme in crate::theme::themes() {
            let bg = read(rgb(theme.background), false);
            for (slot, hex) in theme.ansi.iter().enumerate() {
                let fg = read(rgb(*hex), false);
                let fixed = legible(fg, bg, min);
                assert!(
                    contrast(fixed, bg) >= min - 1e-3,
                    "{} slot {slot} at {min}: {}",
                    theme.id,
                    contrast(fixed, bg)
                );
                if contrast(fg, bg) >= min {
                    assert_eq!(fixed, fg, "{} slot {slot} untouched", theme.id);
                }
            }
        }
    }
}

/// Solarized Light's base01 on its ground: lifted, but kept dark, so it
/// still reads as the same grey-blue rather than flipping to white.
#[test]
fn a_dim_colour_moves_the_least_way_it_can() {
    let (fg, bg) = (read(rgb(0x58_6e75), false), read(rgb(0xfd_f6e3), false));
    let strong = legible(fg, bg, 7.0);
    assert!(contrast(strong, bg) >= 7.0 - 1e-3);
    assert!(
        strong.luminance() < fg.luminance(),
        "darker, on a light ground"
    );
    let grey = read(rgb(0x80_8080), false);
    let on_grey = legible(read(rgb(0x88_8888), false), grey, 3.0);
    assert!(
        contrast(on_grey, grey) >= 3.0 - 1e-3,
        "crosses when it must"
    );
    assert_eq!(
        legible(fg, bg, 30.0),
        Color::BLACK,
        "beyond reach: the best end"
    );
}

#[test]
fn display_p3_reads_wider_than_srgb() {
    let red = rgb(0xff_0000);
    assert_eq!(read(red, true), Color::p3(1.0, 0.0, 0.0));
    let wide = read(red, true);
    assert!(wide.r > 1.0 && wide.g < 0.0, "{wide:?}");
    assert_eq!(
        read(red, false),
        Color {
            r: 1.0,
            g: 0.0,
            b: 0.0,
            a: 1.0
        }
    );
    let white = read(rgb(0xff_ffff), true);
    assert!((white.r - 1.0).abs() < 1e-4 && (white.b - 1.0).abs() < 1e-4);
}

/// Off is the runtime's own exact colours: no contrast step at all.
#[test]
fn the_theme_carries_the_minimum_only_when_on() {
    let ink = Ink::plain(Selection::system());
    assert!(ink.theme().legible.is_none());
    let on = Ink {
        min_contrast: 3.0,
        ..ink
    };
    assert_eq!(on.theme().legible.map(|l| l.min), Some(3.0));
    assert_ne!(on.key(), ink.key(), "the grid repaints when it changes");
}

/// The cursor is the caret's, drawn over the grid: choosing its shape or
/// text colour rebuilds no grid row.
#[test]
fn cursor_choices_leave_the_grid_key_alone() {
    let ink = Ink::plain(Selection::system());
    let cursor = Ink {
        cursor_style: Some(CursorStyle::Bar),
        cursor_text: Some(0x12_3456),
        ..ink
    };
    assert_eq!(cursor.key(), ink.key());
}
