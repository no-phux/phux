use super::*;

/// 13 points at 2x: a 16 × 34 pixel cell, baseline 26 down.
fn lines() -> Lines {
    Lines::new(34, 26., 26., 14.)
}

fn span(cells: i32) -> Cell {
    Cell {
        left: 2 * 16,
        top: 0,
        right: (2 + cells) * 16,
        bottom: 34,
    }
}

fn rects(marks: &[Mark]) -> Vec<Rect> {
    marks
        .iter()
        .map(|mark| match mark {
            Mark::Rect(rect) => *rect,
            Mark::Band(_) => panic!("a band"),
        })
        .collect()
}

#[test]
fn lines_follow_the_face() {
    let lines = lines();
    assert_eq!(lines.thickness, 2, "0.06 em of 26 px");
    assert_eq!(lines.baseline, 26);
    assert!(lines.underline > lines.baseline, "below the baseline");
    assert!(lines.underline + lines.thickness <= 34);
    // Half the x-height above the baseline, centred.
    assert_eq!(lines.strike, 26 - 7 - 1);
    // At 1x a line is still a pixel, and stays inside a short cell.
    let small = Lines::new(17, 13., 13., 7.);
    assert_eq!(small.thickness, 1);
    let cramped = Lines::new(10, 13., 10., 7.);
    assert!(cramped.underline + cramped.thickness <= 10);
}

#[test]
fn single_and_double_bars_span_their_cells() {
    let lines = lines();
    let kind = DecorationKind::Underline(Underline::Single);
    assert_eq!(
        rects(&marks(kind, span(3), 16, lines)),
        [(32, lines.underline, 80, lines.underline + 2)]
    );
    let double = rects(&marks(
        DecorationKind::Underline(Underline::Double),
        span(3),
        16,
        lines,
    ));
    assert_eq!(double.len(), 2);
    assert_eq!(double[1].1 - double[0].1, 4, "a line's gap between");
    assert!(double[1].3 <= 34);
}

#[test]
fn dots_and_dashes_leave_gaps() {
    let lines = lines();
    let dots = rects(&marks(
        DecorationKind::Underline(Underline::Dotted),
        span(3),
        16,
        lines,
    ));
    assert_eq!(dots.len(), 12, "a dot every four pixels");
    for pair in dots.windows(2) {
        assert_eq!(pair[1].0 - pair[0].2, 2, "a gap of a line's width");
    }
    let dashes = rects(&marks(
        DecorationKind::Underline(Underline::Dashed),
        span(3),
        16,
        lines,
    ));
    for pair in dashes.windows(2) {
        assert_eq!(pair[1].0 - pair[0].2, 4, "a gap of a quarter cell");
    }
    assert!(dashes.iter().all(|r| r.2 - r.0 <= 8));
    // A run split in two continues the same dots.
    let whole = marks(
        DecorationKind::Underline(Underline::Dotted),
        span(2),
        16,
        lines,
    );
    let mut halves = marks(
        DecorationKind::Underline(Underline::Dotted),
        Cell {
            right: 48,
            ..span(2)
        },
        16,
        lines,
    );
    halves.extend(marks(
        DecorationKind::Underline(Underline::Dotted),
        Cell {
            left: 48,
            ..span(2)
        },
        16,
        lines,
    ));
    assert_eq!(whole, halves);
}

#[test]
fn a_curl_waves_inside_its_cells_below_the_baseline() {
    let lines = lines();
    let marks = marks(
        DecorationKind::Underline(Underline::Curly),
        span(3),
        16,
        lines,
    );
    assert_eq!(marks.len(), 3, "a band per cell");
    let mut tops = Vec::new();
    let (mut left, mut right) = (f32::MAX, f32::MIN);
    for mark in &marks {
        let Mark::Band(points) = mark else {
            panic!("a rectangle")
        };
        for &[x, y] in points {
            left = left.min(x);
            right = right.max(x);
            assert!(
                (26.0..=34.0).contains(&y),
                "{y} between the baseline and the bottom"
            );
        }
        // The upper edge, left to right.
        tops.extend(points[..points.len() / 2].iter().map(|p| p[1]));
    }
    assert_eq!((left, right), (32., 80.), "exactly its cells");
    let extrema = tops
        .windows(3)
        .filter(|w| (w[1] < w[0] && w[1] <= w[2]) || (w[1] > w[0] && w[1] >= w[2]))
        .count();
    assert!(extrema >= 3, "{extrema} turns: {tops:?}");
    let (low, high) = tops
        .iter()
        .fold((f32::MAX, f32::MIN), |(a, b), y| (a.min(*y), b.max(*y)));
    assert!(high - low >= 2., "it waves: {low}..{high}");
}

/// A baseline at the cell's bottom, which `Lines::new` allows, still draws
/// a curl a line thick inside the cell rather than panicking.
#[test]
fn a_curl_under_a_baseline_at_the_bottom_stays_in_the_cell() {
    for (cell, em) in [(10, 13.), (8, 40.), (1, 13.)] {
        let cramped = Lines::new(cell, em, cell as f32, 7.);
        assert_eq!(cramped.baseline, cramped.cell);
        let span = Cell {
            bottom: cell,
            ..span(2)
        };
        let curl = marks(
            DecorationKind::Underline(Underline::Curly),
            span,
            16,
            cramped,
        );
        assert_eq!(curl.len(), 2, "a band per cell");
        for mark in &curl {
            let Mark::Band(points) = mark else {
                panic!("a rectangle")
            };
            let bottom = cell as f32;
            let top = bottom - cramped.thickness as f32;
            assert!(points.iter().all(|&[_, y]| (top..=bottom).contains(&y)));
        }
    }
}

#[test]
fn strike_and_overline_are_bars() {
    let lines = lines();
    let strike = rects(&marks(DecorationKind::Strikethrough, span(1), 16, lines));
    assert_eq!(strike, [(32, lines.strike, 48, lines.strike + 2)]);
    let over = rects(&marks(DecorationKind::Overline, span(1), 16, lines));
    assert_eq!(over, [(32, 0, 48, 2)]);
}
