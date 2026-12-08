use super::*;

/// Solarized Dark as iTerm writes a preset, components in sRGB.
const SOLARIZED: &str = include_str!("solarized-dark.itermcolors");

#[test]
fn a_preset_reads_its_sixteen_and_named_colours() {
    let theme = parse(SOLARIZED).expect("a theme");
    let ansi = [
        0x07_3642, 0xdc_322f, 0x85_9900, 0xb5_8900, 0x26_8bd2, 0xd3_3682, 0x2a_a198, 0xee_e8d5,
        0x00_2b36, 0xcb_4b16, 0x58_6e75, 0x65_7b83, 0x83_9496, 0x6c_71c4, 0x93_a1a1, 0xfd_f6e3,
    ];
    assert_eq!(theme.ansi, ansi);
    assert_eq!((theme.background, theme.foreground), (0x00_2b36, 0x83_9496));
    assert_eq!(theme.cursor, 0x93_a1a1);
    assert_eq!(theme.cursor_text, Some(0x00_2b36));
    assert_eq!(theme.selection, Some(0x07_3642));
    assert_eq!(theme.selection_fg, Some(0x93_a1a1));
    assert!(theme.dark);
}

/// A one-colour preset: `background` in `space`, a fixed foreground.
fn preset(space: &str, [r, g, b]: [f32; 3]) -> String {
    let colour = |name: &str, space: &str, [r, g, b]: [f32; 3]| {
        format!(
            "<key>{name}</key><dict><key>Color Space</key><string>{space}</string>\
             <key>Red Component</key><real>{r}</real><key>Green Component</key>\
             <real>{g}</real><key>Blue Component</key><real>{b}</real></dict>"
        )
    };
    format!(
        "<plist version=\"1.0\"><dict>{}{}</dict></plist>",
        colour("Background Color", space, [r, g, b]),
        colour("Foreground Color", "sRGB", [1.0, 1.0, 1.0]),
    )
}

#[test]
fn display_p3_components_come_into_srgb() {
    let red = parse(&preset("P3", [1.0, 0.0, 0.0])).expect("a theme");
    assert_eq!(red.background, 0xff_0000, "P3 red is past sRGB's, clamped");
    let grey = parse(&preset("P3", [0.5, 0.5, 0.5])).expect("a theme");
    let [_, r, g, b] = grey.background.to_be_bytes();
    assert!([r, g, b].iter().all(|c| c.abs_diff(0x80) <= 1), "{grey:?}");
    let teal = parse(&preset("P3", [0.0, 0.5, 0.5])).expect("a theme");
    let calibrated = parse(&preset("Calibrated", [0.0, 0.5, 0.5])).expect("a theme");
    assert_ne!(teal.background, calibrated.background, "P3 is converted");
    assert_eq!(calibrated.background, 0x00_8080, "calibrated reads as sRGB");
}

#[test]
fn not_a_preset_is_no_theme() {
    assert_eq!(parse("background = #000000"), None);
    assert_eq!(parse("<plist><dict></dict></plist>"), None);
}
