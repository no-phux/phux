use super::*;

fn nord() -> &'static crate::CatalogTheme {
    crate::catalog()
        .find("nord")
        .expect("the catalog ships nord")
}

/// CIE76 distance between two colours.
fn delta_e(a: Rgb8, b: Rgb8) -> f64 {
    let (a, b) = (lab(a), lab(b));
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

#[test]
fn the_cube_corners_are_the_theme() {
    let t = nord();
    let out = extended(t.bg, t.fg, t.ansi, true);
    let at = |index: usize| out[index - 16];
    assert!(delta_e(at(16), t.bg) < 1.0, "16 is the background");
    assert!(delta_e(at(231), t.fg) < 1.0, "231 is the foreground");
    for (index, slot) in [(196, 1), (46, 2), (226, 3), (21, 4), (201, 5), (51, 6)] {
        assert!(
            delta_e(at(index), t.ansi[slot]) < 2.0,
            "{index} is ANSI {slot}"
        );
    }
}

#[test]
fn the_grey_ramp_climbs_from_background_to_foreground() {
    let t = nord();
    let out = extended(t.bg, t.fg, t.ansi, true);
    let ramp: Vec<f64> = out[216..].iter().map(|c| lab(*c)[0]).collect();
    assert!(ramp.windows(2).all(|w| w[0] <= w[1]), "{ramp:?}");
    assert!(ramp[0] > lab(t.bg)[0], "the background itself is left out");
    assert!(ramp[23] < lab(t.fg)[0], "and so is the foreground");
}

#[test]
fn a_harmonious_light_theme_keeps_sixteen_dark() {
    let (bg, fg) = (Rgb8::hex(0xfd_f6e3), Rgb8::hex(0x58_6e75));
    let ansi = nord().ansi;
    let harmonious = extended(bg, fg, ansi, true);
    assert!(delta_e(harmonious[0], fg) < 1.0, "16 is the dark end");
    assert!(delta_e(harmonious[215], bg) < 1.0, "231 the light one");
    let literal = extended(bg, fg, ansi, false);
    assert!(
        delta_e(literal[0], bg) < 1.0,
        "unharmonious follows the ground"
    );
}

#[test]
fn colours_round_trip_through_lab() {
    for hex in [0x00_0000, 0xff_ffff, 0x2e_3440, 0xbf_616a, 0x12_3456] {
        let c = Rgb8::hex(hex);
        assert_eq!(rgb(lab(c)), c, "{hex:06x}");
    }
}
