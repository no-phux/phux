use super::*;

/// Ink in `pieces`, in device pixels, partial coverage counted partly.
fn ink(pieces: &[Piece]) -> f32 {
    pieces
        .iter()
        .map(|p| (p.rect.2 - p.rect.0) as f32 * (p.rect.3 - p.rect.1) as f32 * p.coverage)
        .sum()
}

/// The fourth cell of a row of `width` × `height` cells.
const fn sized(width: i32, height: i32) -> Cell {
    Cell {
        left: 3 * width,
        top: 0,
        right: 4 * width,
        bottom: height,
    }
}

#[test]
fn legacy_computing_and_powerline_extras_are_drawn_inside_their_cells() {
    let codes = (0xe0b8..=0xe0bf)
        .chain([0xe0d2, 0xe0d4])
        .chain((0x1fb3c..=0x1fb9f).filter(|code| *code != 0x1fb93))
        .chain(0x1cd00..=0x1cde5);
    for code in codes {
        let ch = char::from_u32(code).unwrap();
        assert!(draws(ch), "U+{code:04X}");
        for (width, height) in [(7, 15), (8, 17), (16, 34), (20, 44)] {
            let cell = sized(width, height);
            let drawn = pieces(ch, cell).unwrap();
            assert!(ink(&drawn) > 0., "U+{code:04X} at {width}x{height}");
            for piece in drawn {
                let (l, t, r, b) = piece.rect;
                assert!(
                    l >= cell.left && t >= 0 && r <= cell.right && b <= height && r > l && b > t,
                    "U+{code:04X} at {width}x{height}: {:?}",
                    piece.rect
                );
            }
        }
    }
    assert!(!draws('\u{1fb93}'), "unassigned");
}

/// A slanted separator reaches the cell's top and bottom rows at any
/// height, so slanted prompt segments join without a seam.
#[test]
fn slants_touch_both_edges() {
    for code in [
        0xe0b8, 0xe0b9, 0xe0ba, 0xe0bb, 0xe0bc, 0xe0bd, 0xe0be, 0xe0bf,
    ] {
        let ch = char::from_u32(code).unwrap();
        for height in 15..=40 {
            let cell = sized(height / 2, height);
            let drawn = pieces(ch, cell).unwrap();
            assert!(
                drawn.iter().any(|p| p.rect.1 == 0),
                "U+{code:04X} {height} top"
            );
            assert!(
                drawn.iter().any(|p| p.rect.3 == height),
                "U+{code:04X} {height} bottom"
            );
        }
    }
    // A filled slant covers half its cell.
    let area = ink(&pieces('\u{e0b8}', sized(20, 44)).unwrap());
    assert!((area - 440.).abs() < 4., "{area}");
}

#[test]
fn trapezoids_leave_a_rule_at_the_middle() {
    let cell = sized(20, 44);
    let drawn = pieces('\u{e0d2}', cell).unwrap();
    let row = |y: i32| -> f32 {
        let on: Vec<Piece> = drawn.iter().copied().filter(|p| p.rect.1 == y).collect();
        ink(&on)
    };
    assert!(row(0) > 19., "full at the top: {}", row(0));
    assert!(row(43) > 19., "full at the bottom: {}", row(43));
    assert!(row(21) < 0.01 && row(22) < 0.01, "the gap");
    // U+E0D4 mirrors it: ink starts at the right edge.
    let mirrored = pieces('\u{e0d4}', cell).unwrap();
    assert!(
        mirrored
            .iter()
            .any(|p| p.rect.2 == cell.right && p.rect.1 == 10)
    );
    assert!(
        !mirrored
            .iter()
            .any(|p| p.rect.0 == cell.left && p.rect.1 == 10)
    );
}

#[test]
fn mosaics_wedges_and_their_inverses_cover_what_they_name() {
    let cell = sized(20, 42);
    // 🬼: the triangle from two thirds down the left edge to the bottom centre.
    let area = ink(&pieces('\u{1fb3c}', cell).unwrap());
    assert!((area - 10. * 14. / 2.).abs() < 3., "{area}");
    // An edge triangle and its inverse make the whole cell.
    for edge in 0..4 {
        let solid = ink(&pieces(char::from_u32(0x1fb6c + edge).unwrap(), cell).unwrap());
        let inverse = ink(&pieces(char::from_u32(0x1fb68 + edge).unwrap(), cell).unwrap());
        assert!(
            (solid + inverse - 840.).abs() < 1.,
            "edge {edge}: {solid} + {inverse}"
        );
        assert!((solid - 210.).abs() < 3., "edge {edge}: {solid}");
    }
    // Half shades are half the cell at half coverage.
    let shade = ink(&pieces('\u{1fb8c}', cell).unwrap());
    assert!((shade - 210.).abs() < 1., "{shade}");
    // Upper three quarters, on whole pixels.
    let quarters = pieces('\u{1fb85}', cell).unwrap();
    assert_eq!(quarters[0].rect, (60, 0, 80, 32));
    // Hatches fill about half the cell with light diagonals.
    for code in ['\u{1fb98}', '\u{1fb99}'] {
        let hatch = ink(&pieces(code, cell).unwrap());
        assert!(hatch > 840. * 0.3 && hatch < 840. * 0.7, "{hatch}");
    }
}

#[test]
fn octants_light_eighths_of_the_cell() {
    assert_eq!(legacy::octant_bits(0), 0b100, "U+1CD00 is BLOCK OCTANT-3");
    assert_eq!(
        legacy::octant_bits(15),
        0b1_0111,
        "U+1CD0F is BLOCK OCTANT-1235"
    );
    let mut last = 0;
    for index in 0..230 {
        let bits = legacy::octant_bits(index);
        assert!(bits > last, "octants run in pattern order");
        last = bits;
    }
    for (width, height) in [(8, 17), (16, 34), (21, 45)] {
        let cell = sized(width, height);
        for code in 0x1cd00..=0x1cde5 {
            let ch = char::from_u32(code).unwrap();
            let lit = legacy::octant_bits(code - 0x1cd00).count_ones() as f32;
            let expected = lit * (width * height) as f32 / 8.;
            let area = ink(&pieces(ch, cell).unwrap());
            let slack = lit * width.max(height) as f32;
            assert!(
                (area - expected).abs() <= slack,
                "U+{code:04X} at {width}x{height}: {area} vs {expected}"
            );
        }
    }
}

/// Complementary block elements share an edge on a whole device pixel.
#[test]
fn blocks_snap_to_device_pixels() {
    let regions = |s: &str| crate::draw::block_regions(s.as_bytes()).unwrap();
    for (width, height) in [(7, 15), (8, 17), (17, 35), (25, 51)] {
        let cell = sized(width, height);
        let upper = block(regions("▀"), cell)[0];
        let lower = block(regions("▄"), cell)[0];
        assert_eq!(upper.3, lower.1, "{width}x{height}");
        assert_eq!((upper.1, lower.3), (0, height));
        let eighth = block(regions("▁"), cell)[0];
        assert!(eighth.3 - eighth.1 >= 1 && eighth.3 == height);
        let left = block(regions("▌"), cell)[0];
        let right = block(regions("▐"), cell)[0];
        assert_eq!(left.2, right.0);
        assert_eq!((left.0, right.2), (cell.left, cell.right));
    }
}
