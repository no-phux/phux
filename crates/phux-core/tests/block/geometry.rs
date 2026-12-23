//! `right`, `left`, `above` and `below`, against rectangles drawn another
//! way: on a canvas of whole numbers so large that every divider lands on
//! one.

use phux_core::block::{Axis, BlockKey, LayoutNode, MAX_LAYOUT_DEPTH, Side, Stack, neighbors};
use proptest::prelude::*;

use crate::support::{RANDOM_DEPTH, block_key, column, layouts, leaf, row, stack};

const SIDES: [Side; 4] = [Side::Left, Side::Right, Side::Above, Side::Below];

/// Left, top, right, bottom.
type Drawn = ([u128; 4], Vec<BlockKey>);

fn draw(node: &LayoutNode<Stack>, [left, top, right, bottom]: [u128; 4], out: &mut Vec<Drawn>) {
    let split = match node {
        LayoutNode::Leaf(stack) => {
            out.push(([left, top, right, bottom], stack.blocks().to_vec()));
            return;
        }
        LayoutNode::Split(split) => split,
    };
    let cut = |from: u128, to: u128| {
        let scaled = (to - from) * u128::from(split.share.get());
        assert_eq!(scaled % 10_000, 0, "the canvas is too small");
        from + scaled / 10_000
    };
    let (first, second) = match split.axis {
        Axis::Row => {
            let x = cut(left, right);
            ([left, top, x, bottom], [x, top, right, bottom])
        }
        Axis::Column => {
            let y = cut(top, bottom);
            ([left, top, right, y], [left, y, right, bottom])
        }
    };
    draw(&split.first, first, out);
    draw(&split.second, second, out);
}

/// The stacks touching `side` of `of`, in order along it.
fn expected(drawn: &[Drawn], of: &Drawn, side: Side) -> Vec<Vec<BlockKey>> {
    let [left, top, right, bottom] = of.0;
    let mut found: Vec<_> = drawn
        .iter()
        .filter(|([l, t, r, b], _)| {
            let beside = top.max(*t) < bottom.min(*b);
            let over = left.max(*l) < right.min(*r);
            match side {
                Side::Left => *r == left && beside,
                Side::Right => *l == right && beside,
                Side::Above => *b == top && over,
                Side::Below => *t == bottom && over,
            }
        })
        .collect();
    found.sort_by_key(|([l, t, ..], _)| match side.axis() {
        Axis::Row => *t,
        Axis::Column => *l,
    });
    found
        .into_iter()
        .map(|(_, blocks)| blocks.clone())
        .collect()
}

fn found(layout: &LayoutNode<Stack>, block: BlockKey, side: Side) -> Vec<Vec<BlockKey>> {
    let stacks = neighbors(layout, block, side).unwrap();
    stacks.into_iter().map(|s| s.blocks().to_vec()).collect()
}

fn ids(layout: &LayoutNode<Stack>, block: u8, side: Side) -> Vec<Vec<u8>> {
    let id = |key: &BlockKey| key.as_bytes()[0];
    let stacks = found(layout, block_key(block), side);
    stacks.iter().map(|s| s.iter().map(id).collect()).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(2000))]

    #[test]
    fn right_matches_the_drawn_rectangles(layout in layouts()) {
        let edge = 10_000_u128.pow(RANDOM_DEPTH);
        let mut drawn = Vec::new();
        draw(&layout, [0, 0, edge, edge], &mut drawn);
        for spot in &drawn {
            for side in SIDES {
                for block in &spot.1 {
                    prop_assert_eq!(
                        found(&layout, *block, side),
                        expected(&drawn, spot, side),
                        "{:?} of {:?}", side, block
                    );
                }
            }
        }
    }

    #[test]
    fn a_neighbor_has_you_on_its_other_side(layout in layouts()) {
        for block in layout.blocks() {
            let own = layout.stack_of(block).unwrap().blocks().to_vec();
            for side in SIDES {
                for other in found(&layout, block, side) {
                    prop_assert!(found(&layout, other[0], side.opposite()).contains(&own));
                }
            }
        }
    }
}

#[test]
fn the_design_page_example() {
    // An agent on the left; a shell and an app over the logs on the right.
    let layout = row(
        3333,
        leaf(1),
        column(5000, row(5000, leaf(2), leaf(3)), leaf(4)),
    );
    assert_eq!(ids(&layout, 1, Side::Right), [[2], [4]]);
    assert_eq!(ids(&layout, 2, Side::Right), [[3]]);
    assert_eq!(ids(&layout, 2, Side::Below), [[4]]);
    assert_eq!(ids(&layout, 4, Side::Above), [[2], [3]]);
    assert!(ids(&layout, 3, Side::Right).is_empty());
    assert!(neighbors(&layout, block_key(9), Side::Right).is_none());
}

#[test]
fn a_corner_is_not_a_side_even_where_floats_say_it_is() {
    // 0.7 + 0.3 * 0.3 is 0.79, but not in f32 or f64: rounding would let
    // block 5 reach a sliver above the divider beside block 1.
    let layout = row(
        5000,
        column(7900, leaf(1), leaf(2)),
        column(7000, leaf(3), column(3000, leaf(4), leaf(5))),
    );
    let lower = (1.0 - 0.7_f64) * 0.3;
    assert!(0.7 + lower < 0.79);
    assert_eq!(ids(&layout, 1, Side::Right), [[3], [4]]);
    assert_eq!(ids(&layout, 2, Side::Right), [[5]]);
    assert_eq!(ids(&layout, 5, Side::Left), [[2]]);
}

#[test]
fn the_smallest_step_at_the_deepest_level_still_counts() {
    // Two columns of equal halves, halved again and again toward the middle.
    // The left one's last divider is one ten-thousandth of its strip lower.
    let depth = u8::try_from(MAX_LAYOUT_DEPTH).unwrap() - 2;
    let halves = |base: u8, last: u16| {
        let end = column(last, leaf(base), leaf(base + 1));
        (2..depth).fold(end, |inner, n| column(5000, leaf(base + n), inner))
    };
    let layout = row(5000, halves(1, 5001), halves(100, 5000));
    assert_eq!(ids(&layout, 1, Side::Right), [[100], [101]]);
    assert_eq!(ids(&layout, 2, Side::Right), [[101]]);
    let level = row(5000, halves(1, 5000), halves(100, 5000));
    assert_eq!(ids(&level, 1, Side::Right), [[100]]);
    assert_eq!(ids(&level, 2, Side::Right), [[101]]);
}

#[test]
fn a_stack_is_one_neighbor_and_looks_from_one_spot() {
    let layout = row(5000, stack(&[1, 2], 0), stack(&[3, 4], 1));
    assert_eq!(ids(&layout, 2, Side::Right), [[3, 4]]);
    assert_eq!(ids(&layout, 3, Side::Left), [[1, 2]]);
}
