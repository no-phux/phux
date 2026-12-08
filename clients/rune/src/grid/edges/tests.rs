use super::*;
use crate::test_support::terminal::Replica;
use crate::theme::Selection;
use phux_client_runtime::publication::Rgb;

const MOCHA: Rgb = Rgb {
    r: 30,
    g: 30,
    b: 46,
};

/// The edges of the frame `bytes` draws in a 10×4 terminal.
fn edges_of(bytes: &str, mode: PaddingColor) -> Edges {
    let mut replica = Replica::new(10, 4, 1);
    replica.feed(bytes);
    let frame = replica
        .client
        .acquire_view(replica.views[0])
        .expect("a frame");
    edges(&frame, &Ink::plain(Selection::system()).theme(), mode)
}

fn whole(n: u16) -> Vec<Span> {
    vec![Span {
        start: 0,
        end: n,
        color: super::super::color(MOCHA),
    }]
}

#[test]
fn a_full_screen_background_extends_every_side() {
    let painted = "\x1b[?1049h\x1b[48;2;30;30;46m\x1b[2J";
    for mode in [PaddingColor::Auto, PaddingColor::Always] {
        let edges = edges_of(painted, mode);
        assert_eq!(edges.top, whole(10), "{mode:?}");
        assert_eq!(edges.bottom, whole(10));
        assert_eq!(edges.left, whole(4));
        assert_eq!(edges.right, whole(4));
    }
    assert_eq!(edges_of(painted, PaddingColor::Off), Edges::default());
}

#[test]
fn a_prompt_segment_extends_only_under_always() {
    let prompt = "\x1b[4;1H\x1b[48;2;30;30;46m~ \x1b[0m$ ";
    let auto = edges_of(prompt, PaddingColor::Auto);
    assert_eq!(auto, Edges::default(), "one segment is not a background");
    let always = edges_of(prompt, PaddingColor::Always);
    assert_eq!(always.bottom, whole(2));
    assert_eq!(always.left.len(), 1);
    assert!(always.right.is_empty(), "the row ends in the default");
}

#[test]
fn the_default_background_never_extends() {
    for mode in [PaddingColor::Auto, PaddingColor::Always] {
        assert_eq!(edges_of("hello\r\nworld", mode), Edges::default());
    }
}

#[test]
fn a_powerline_row_keeps_the_theme_under_auto() {
    let bar = "\x1b[48;2;30;30;46m\x1b[2J\x1b[1;10H\u{e0b0}";
    let edges = edges_of(bar, PaddingColor::Auto);
    assert!(edges.top.is_empty(), "the separator's row");
    assert_eq!(edges.bottom, whole(10));
    assert_eq!(
        edges.left,
        vec![Span {
            start: 1,
            ..whole(4)[0]
        }]
    );
}

#[test]
fn strips_cover_the_padding_and_the_remainder() {
    let m = Metrics::new(13.0, 2.0);
    let span = whole(10)[0];
    assert_eq!(across(&span, 10, m.cell_w, 10.0, (true, true)), (0.0, None));
    let inner = Span {
        start: 2,
        end: 5,
        ..span
    };
    let (x, w) = across(&inner, 10, m.cell_w, 10.0, (true, true));
    assert_eq!((x, w), (10.0 + 2.0 * m.cell_w, Some(3.0 * m.cell_w)));
    let (y, h) = across(&whole(4)[0], 4, m.cell_h, 10.0, (false, false));
    assert_eq!(
        (y, h),
        (10.0, Some(4.0 * m.cell_h)),
        "the top and bottom take the corners"
    );
}
