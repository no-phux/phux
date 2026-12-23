//! A screen in rectangles.

use phux_client_core::blocks::{Area, Measure, Screen, Spot, Tiles};
use phux_client_core::layout::{LayoutNode as Tree1, Rect, SplitDir};
use phux_client_core::multi_pane::pane_rects_in;
use phux_core::block::{Axis, BlockKey, LayoutNode, Share};
use phux_protocol::ResourceId;
use proptest::prelude::*;

fn key(n: u32) -> BlockKey {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    BlockKey::from_bytes(bytes)
}

/// The same random layout as this module and as 1.x have it.
fn layouts() -> impl Strategy<Value = (LayoutNode<Spot>, Tree1)> {
    let leaf = Just(LayoutNode::Leaf(()));
    let shape = leaf.prop_recursive(5, 24, 2, |inner| {
        (any::<bool>(), 1..Share::WHOLE, inner.clone(), inner).prop_map(|(row, part, a, b)| {
            let axis = if row { Axis::Row } else { Axis::Column };
            LayoutNode::split(axis, Share::new(part).unwrap(), a, b)
        })
    });
    shape.prop_map(|shape| {
        let mut next = 0;
        both(&shape, &mut next)
    })
}

fn both(node: &LayoutNode<()>, next: &mut u32) -> (LayoutNode<Spot>, Tree1) {
    let split = match node {
        LayoutNode::Leaf(()) => {
            *next += 1;
            let spot = Spot {
                drawn: key(*next),
                member: key(*next),
                strip: vec![key(*next)],
                guests: Vec::new(),
            };
            return (
                LayoutNode::Leaf(spot),
                Tree1::Leaf(ResourceId::local(*next)),
            );
        }
        LayoutNode::Split(split) => split,
    };
    let (first, left) = both(&split.first, next);
    let (second, right) = both(&split.second, next);
    let dir = match split.axis {
        Axis::Row => SplitDir::Horizontal,
        Axis::Column => SplitDir::Vertical,
    };
    let ratio = f32::from(split.share.get()) / f32::from(Share::WHOLE);
    let tree = Tree1::Split {
        dir,
        ratio,
        left: Box::new(left),
        right: Box::new(right),
    };
    let new = LayoutNode::split(split.axis, split.share, first, second);
    (new, tree)
}

const fn screen(layout: LayoutNode<Spot>) -> Screen {
    Screen {
        tab: None,
        layout,
        floating: Vec::new(),
        focus: BlockKey::from_bytes([1; 16]),
        zoomed: false,
    }
}

fn fills(tiles: &Tiles, area: Area) {
    let mut seen = vec![0_u8; (area.width * area.height) as usize];
    let spots = tiles.spots.iter().map(|tile| tile.area);
    let dividers = tiles.dividers.iter().map(|divider| divider.area);
    for part in spots.chain(dividers) {
        for y in part.y..part.y + part.height {
            for x in part.x..part.x + part.width {
                assert!(area.holds(x, y));
                seen[((y - area.y) * area.width + x - area.x) as usize] += 1;
            }
        }
    }
    assert!(seen.iter().all(|times| *times == 1), "a hole or an overlap");
}

proptest! {
    #[test]
    fn rectangles_fill_the_area_exactly(
        (layout, _) in layouts(),
        (x, y, width, height) in (0..9_u32, 0..9_u32, 0..90_u32, 0..60_u32),
        gap in 0..4_u32,
    ) {
        let area = Area { x, y, width, height };
        for measure in [Measure::CELLS, Measure::pixels(gap)] {
            let tiles = screen(layout.clone()).tile(area, measure);
            prop_assert_eq!(tiles.spots.len(), layout.leaves().len());
            fills(&tiles, area);
        }
    }

    #[test]
    fn cells_are_cut_as_1x_cuts_them(
        (layout, tree) in layouts(),
        (width, height) in (1..240_u16, 1..100_u16),
    ) {
        let area = Area { x: 3, y: 1, width: width.into(), height: height.into() };
        let tiles = screen(layout).tile(area, Measure::CELLS);
        let old = pane_rects_in(&tree, Rect { x: 3, y: 1, w: width, h: height });
        for (n, tile) in (1..).zip(&tiles.spots) {
            let rect = old[&ResourceId::local(n)];
            let same = [rect.x, rect.y, rect.w, rect.h].map(u32::from);
            let new = tile.area;
            // A share that is no `f32` may land on the other side of a half.
            let close = [new.x, new.y, new.width, new.height].into_iter().zip(same);
            for (ours, theirs) in close {
                prop_assert!(ours.abs_diff(theirs) <= 1, "{:?} {:?}", new, rect);
            }
        }
    }

    #[test]
    fn dragging_a_divider_puts_it_under_the_pointer(
        part in 1..Share::WHOLE,
        row in any::<bool>(),
        (width, height) in (10..9000_u32, 10..9000_u32),
        to in 0..9000_u32,
        gap in 0..4_u32,
    ) {
        let axis = if row { Axis::Row } else { Axis::Column };
        let leaf = |n| LayoutNode::Leaf(Spot {
            drawn: key(n), member: key(n), strip: vec![key(n)], guests: Vec::new(),
        });
        let cut = |share| {
            let layout = LayoutNode::split(axis, share, leaf(1), leaf(2));
            let area = Area { x: 5, y: 7, width, height };
            screen(layout).tile(area, Measure::pixels(gap))
        };
        let divider = cut(Share::new(part).unwrap()).dividers[0];
        prop_assert_eq!(divider.between, (key(1), key(2)));
        let (start, length) = if row { (5, width) } else { (7, height) };
        let to = start + 1 + to % (length - gap - 1).max(1);
        let share = divider.share_at(to, to);
        let moved = cut(share).dividers[0].area;
        prop_assert_eq!(if row { moved.x } else { moved.y }, to);
    }
}

#[test]
fn a_pointer_finds_the_divider_it_is_near() {
    let leaf = |n| {
        LayoutNode::Leaf(Spot {
            drawn: key(n),
            member: key(n),
            strip: vec![key(n)],
            guests: Vec::new(),
        })
    };
    let right = LayoutNode::split(Axis::Column, Share::HALF, leaf(2), leaf(3));
    let layout = LayoutNode::split(Axis::Row, Share::HALF, leaf(1), right);
    let area = Area {
        x: 10,
        y: 0,
        width: 101,
        height: 41,
    };
    let tiles = screen(layout).tile(area, Measure::CELLS);
    let at = |x, y, reach| tiles.divider_at(x, y, reach).map(|found| found.between);
    let (upright, level) = (Some((key(1), key(2))), Some((key(2), key(3))));
    assert_eq!((at(60, 5, 0), at(59, 5, 0)), (upright, None));
    assert_eq!((at(58, 5, 2), at(57, 5, 2)), (upright, None));
    assert_eq!((at(62, 5, 2), at(63, 5, 2)), (upright, None));
    assert_eq!((at(80, 20, 0), at(80, 22, 1)), (level, None));
    // The level one ends at the upright one.
    assert_eq!(at(30, 20, 5), None);
    // As near to both: the inner one.
    assert_eq!(at(61, 21, 5), level);
    assert_eq!(at(61, 20, 5), level);
    assert_eq!(tiles.at(10, 0).unwrap().spot.drawn, key(1));
    assert_eq!(tiles.at(110, 40).unwrap().spot.drawn, key(3));
    assert_eq!(tiles.at(60, 0), None);
    assert_eq!(tiles.at(111, 0), None);
    // A divider that takes no room is still there to grab.
    let two = LayoutNode::split(Axis::Row, Share::HALF, leaf(1), leaf(2));
    let area = Area { x: 0, ..area };
    let tiles = screen(two).tile(Area { width: 100, ..area }, Measure::pixels(0));
    assert_eq!(
        tiles.divider_at(48, 3, 2).unwrap().between,
        (key(1), key(2))
    );
    assert_eq!(tiles.divider_at(47, 3, 2), None);
}

#[test]
fn every_spot_keeps_its_least_while_there_is_room() {
    let leaf = |n| {
        LayoutNode::Leaf(Spot {
            drawn: key(n),
            member: key(n),
            strip: vec![key(n)],
            guests: Vec::new(),
        })
    };
    let most = Share::new(9999).unwrap();
    let two = LayoutNode::split(Axis::Row, Share::HALF, leaf(3), leaf(4));
    let second = LayoutNode::split(Axis::Column, Share::HALF, leaf(2), two);
    let layout = LayoutNode::split(Axis::Row, most, leaf(1), second);
    let widths = |width| -> Vec<u32> {
        let area = Area {
            x: 0,
            y: 0,
            width,
            height: 9,
        };
        let tiles = screen(layout.clone()).tile(area, Measure::CELLS);
        tiles.spots.iter().map(|tile| tile.area.width).collect()
    };
    assert_eq!(widths(9), [3, 5, 2, 2]);
    // No room for that: everyone by their share.
    assert_eq!(widths(7), [6, 0, 0, 0]);
}
