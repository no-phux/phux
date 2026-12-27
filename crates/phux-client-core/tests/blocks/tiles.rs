//! A screen in rectangles.

use phux_client_core::blocks::{Area, Measure, Screen, Spot, Tiles};
use phux_core::block::{Axis, BlockKey, LayoutNode, Share};
use proptest::prelude::*;

fn key(n: u32) -> BlockKey {
    let mut bytes = [0; 16];
    bytes[..4].copy_from_slice(&n.to_be_bytes());
    BlockKey::from_bytes(bytes)
}

fn layouts() -> impl Strategy<Value = LayoutNode<Spot>> {
    let leaf = Just(LayoutNode::Leaf(()));
    let shape = leaf.prop_recursive(5, 24, 2, |inner| {
        (any::<bool>(), 1..Share::WHOLE, inner.clone(), inner).prop_map(|(row, part, a, b)| {
            let axis = if row { Axis::Row } else { Axis::Column };
            LayoutNode::split(axis, Share::new(part).unwrap(), a, b)
        })
    });
    shape.prop_map(|shape| {
        let mut next = 0;
        numbered(&shape, &mut next)
    })
}

fn numbered(node: &LayoutNode<()>, next: &mut u32) -> LayoutNode<Spot> {
    let split = match node {
        LayoutNode::Leaf(()) => {
            *next += 1;
            let spot = Spot {
                drawn: key(*next),
                member: key(*next),
                strip: vec![key(*next)],
                guests: Vec::new(),
            };
            return LayoutNode::Leaf(spot);
        }
        LayoutNode::Split(split) => split,
    };
    let first = numbered(&split.first, next);
    let second = numbered(&split.second, next);
    LayoutNode::split(split.axis, split.share, first, second)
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
        layout in layouts(),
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

}

#[test]
fn a_pointer_finds_the_spot_it_is_in() {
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
    let between: Vec<_> = tiles.dividers.iter().map(|found| found.between).collect();
    assert_eq!(between, [(key(1), key(2)), (key(2), key(3))]);
    assert_eq!(tiles.at(10, 0).unwrap().spot.drawn, key(1));
    assert_eq!(tiles.at(110, 40).unwrap().spot.drawn, key(3));
    assert_eq!(tiles.at(60, 0), None);
    assert_eq!(tiles.at(111, 0), None);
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
