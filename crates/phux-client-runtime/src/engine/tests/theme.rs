use super::*;

fn grey_theme(base: u8) -> TerminalTheme {
    TerminalTheme {
        ansi16: std::array::from_fn(|i| [base + u8::try_from(i).expect("16 entries"); 3]),
        extended: false,
        foreground: [250; 3],
        background: [base; 3],
        cursor: [200; 3],
    }
}

/// ADR-0157: a theme set before attach colours the first frame, an
/// application's OSC 4 in the stream still wins for its entry, and a live
/// theme change republishes the visible terminal with the new palette.
#[test]
fn the_terminal_theme_colours_published_frames_and_follows_live_changes() {
    let (owner, publication) = owner();
    owner.set_terminal_theme(Some(grey_theme(100)));
    let terminal = id(1);
    attach(&owner, &terminal, b"\x1b]4;3;rgb:03/03/03\x1b\\themed");
    let first = publication.acquire(&terminal).expect("published");
    let rgb = |c: crate::publication::Rgb| [c.r, c.g, c.b];
    assert_eq!(rgb(first.colors.palette[1]), [101; 3]);
    assert_eq!(rgb(first.colors.palette[3]), [3; 3], "the app's OSC 4 wins");
    assert_eq!(rgb(first.colors.background), [100; 3]);
    assert!(first.colors.has_background);

    owner.set_terminal_theme(Some(grey_theme(40)));
    let second = publication.acquire(&terminal).expect("republished");
    assert!(second.generation > first.generation);
    assert_eq!(rgb(second.colors.palette[1]), [41; 3]);
    assert_eq!(rgb(second.colors.palette[3]), [3; 3]);
    assert_eq!(rgb(second.colors.background), [40; 3]);

    owner.set_terminal_theme(None);
    let cleared = publication.acquire(&terminal).expect("republished");
    assert!(
        !cleared.colors.has_background,
        "clearing hands defaults back to the renderer"
    );
    assert_eq!(
        rgb(cleared.colors.background),
        [0; 3],
        "not the last theme's"
    );
    assert_eq!(rgb(cleared.colors.foreground), [255; 3]);
}

/// A generated extended palette colours a 256-colour cell: the frame
/// publishes the theme's entry, not xterm's cube.
#[test]
fn an_extended_palette_colours_indexed_cells() {
    let (owner, publication) = owner();
    let theme = TerminalTheme {
        ansi16: std::array::from_fn(|i| {
            let i = u8::try_from(i).expect("16 entries");
            [i * 15, 255 - i * 15, 40]
        }),
        extended: true,
        ..grey_theme(10)
    };
    owner.set_terminal_theme(Some(theme));
    let rgb8 = |[r, g, b]: [u8; 3]| phux_design::Rgb8 { r, g, b };
    let generated = phux_design::extended(
        rgb8(theme.background),
        rgb8(theme.foreground),
        theme.ansi16.map(rgb8),
        true,
    )[180];
    let want = [generated.r, generated.g, generated.b];
    assert_ne!(want, [255, 0, 0], "xterm's 196 would pass too");
    let terminal = id(1);
    attach(&owner, &terminal, b"\x1b[38;5;196mred");
    let frame = publication.acquire(&terminal).expect("published");
    let cell = frame.cell(0, 0).expect("a cell");
    assert_eq!(
        [cell.foreground_r, cell.foreground_g, cell.foreground_b],
        want
    );
    let entry = frame.colors.palette[196];
    assert_eq!([entry.r, entry.g, entry.b], want);
}
