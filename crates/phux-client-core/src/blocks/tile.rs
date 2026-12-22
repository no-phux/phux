//! [`Tiles`]: a [`Screen`] in rectangles, and the dividers between them.

use phux_core::block::{Axis, BlockKey, LayoutNode, Share};

use super::screen::{Screen, Spot};

/// A rectangle in whole units: cells, or the device's own pixels.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub struct Area {
    /// Its left edge.
    pub x: u32,
    /// Its upper edge.
    pub y: u32,
    /// Across.
    pub width: u32,
    /// Down.
    pub height: u32,
}

/// What the units are good for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measure {
    /// How much a divider takes.
    pub gap: u32,
    /// The least a spot gets, across and down, while there is room for that
    /// everywhere.
    pub least: (u32, u32),
}

impl Measure {
    /// Character cells: a divider is one cell, a spot at least two by one.
    pub const CELLS: Self = Self {
        gap: 1,
        least: (2, 1),
    };

    /// Pixels, with dividers this wide.
    #[must_use]
    pub const fn pixels(gap: u32) -> Self {
        let least = (1, 1);
        Self { gap, least }
    }
}

/// A screen in rectangles. Together with the dividers they fill the area
/// they were cut from, with no hole and no overlap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tiles {
    /// The spots, first sides first.
    pub spots: Vec<Tile>,
    /// The dividers between them, outer ones first.
    pub dividers: Vec<Divider>,
}

/// One spot and where it is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Tile {
    /// Where.
    pub area: Area,
    /// The spot.
    pub spot: Spot,
}

/// One divider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Divider {
    /// Where. Empty when a divider takes no room.
    pub area: Area,
    /// How the two sides are arranged. A [`Axis::Row`] is dragged sideways.
    pub axis: Axis,
    /// A block on the first side and one on the second. They name it in
    /// [`super::Request::divider`] and [`super::Own::set_divider`].
    pub between: (BlockKey, BlockKey),
    /// Where the first side begins along the axis.
    start: u32,
    /// What the two sides share.
    room: u32,
}

impl Screen {
    /// Cut `area` up. Every client and every size owner gets the same
    /// rectangles for the same area and measure.
    ///
    /// The first side of a split gets its share of what the divider leaves,
    /// to the nearest unit, and the second gets the rest.
    #[must_use]
    pub fn tile(&self, area: Area, measure: Measure) -> Tiles {
        let mut out = Tiles {
            spots: Vec::new(),
            dividers: Vec::new(),
        };
        cut(&self.layout, area, measure, &mut out);
        out
    }
}

impl Tiles {
    /// The spot at a point.
    #[must_use]
    pub fn at(&self, x: u32, y: u32) -> Option<&Tile> {
        self.spots.iter().find(|tile| tile.area.holds(x, y))
    }

    /// The divider at a point, or the nearest at most `reach` from it across
    /// its own direction. Of two as near, the inner one.
    #[must_use]
    pub fn divider_at(&self, x: u32, y: u32, reach: u32) -> Option<&Divider> {
        let near = self.dividers.iter().filter_map(|divider| {
            let away = divider.distance(x, y)?;
            (away <= reach).then_some((away, divider))
        });
        let nearest = near.reduce(|best, next| if next.0 <= best.0 { next } else { best });
        nearest.map(|(_, divider)| divider)
    }
}

impl Divider {
    /// The share that puts this divider at a point.
    #[must_use]
    pub fn share_at(&self, x: u32, y: u32) -> Share {
        let at = match self.axis {
            Axis::Row => x,
            Axis::Column => y,
        };
        let first = u64::from(at.saturating_sub(self.start).min(self.room));
        let (room, whole) = (u64::from(self.room).max(1), u64::from(Share::WHOLE));
        let part = (first * whole + room / 2) / room;
        let part = u16::try_from(part.clamp(1, whole - 1)).unwrap_or(Share::HALF.get());
        Share::new(part).unwrap_or(Share::HALF)
    }

    /// How far a point is from it, if it is beside it.
    fn distance(&self, x: u32, y: u32) -> Option<u32> {
        let area = self.area;
        let (at, from, size, beside) = match self.axis {
            Axis::Row => (x, area.x, area.width, within(y, area.y, area.height)),
            Axis::Column => (y, area.y, area.height, within(x, area.x, area.width)),
        };
        let last = from + size.saturating_sub(1);
        beside.then(|| from.saturating_sub(at).max(at.saturating_sub(last)))
    }
}

const fn within(at: u32, from: u32, size: u32) -> bool {
    at >= from && at - from < size
}

impl Area {
    /// Whether a point is in it.
    #[must_use]
    pub const fn holds(self, x: u32, y: u32) -> bool {
        within(x, self.x, self.width) && within(y, self.y, self.height)
    }

    /// Its start and length along an axis.
    const fn along(self, axis: Axis) -> (u32, u32) {
        match axis {
            Axis::Row => (self.x, self.width),
            Axis::Column => (self.y, self.height),
        }
    }

    /// The part of it with this start and length along an axis.
    const fn part(self, axis: Axis, start: u32, length: u32) -> Self {
        match axis {
            Axis::Row => Self {
                x: start,
                width: length,
                ..self
            },
            Axis::Column => Self {
                y: start,
                height: length,
                ..self
            },
        }
    }
}

fn cut(node: &LayoutNode<Spot>, area: Area, measure: Measure, out: &mut Tiles) {
    let split = match node {
        LayoutNode::Leaf(spot) => {
            let spot = spot.clone();
            out.spots.push(Tile { area, spot });
            return;
        }
        LayoutNode::Split(split) => split,
    };
    let axis = split.axis;
    let (start, length) = area.along(axis);
    let gap = measure.gap.min(length);
    let room = length - gap;
    let (least_first, least_second) = (
        least(&split.first, axis, measure),
        least(&split.second, axis, measure),
    );
    let first = nearest(room, split.share);
    let first = if least_first.saturating_add(least_second) <= room {
        first.clamp(least_first, room - least_second)
    } else {
        first
    };
    let divider = start + first;
    out.dividers.push(Divider {
        area: area.part(axis, divider, gap),
        axis,
        between: (a_block(&split.first), a_block(&split.second)),
        start,
        room,
    });
    cut(&split.first, area.part(axis, start, first), measure, out);
    let second = area.part(axis, divider + gap, room - first);
    cut(&split.second, second, measure, out);
}

/// `share` of `room`, to the nearest unit.
fn nearest(room: u32, share: Share) -> u32 {
    let whole = u64::from(Share::WHOLE);
    let part = (u64::from(room) * u64::from(share.get()) + whole / 2) / whole;
    u32::try_from(part).unwrap_or(room)
}

/// The least a part of a layout needs along an axis.
fn least(node: &LayoutNode<Spot>, axis: Axis, measure: Measure) -> u32 {
    let split = match node {
        LayoutNode::Leaf(_) if axis == Axis::Row => return measure.least.0,
        LayoutNode::Leaf(_) => return measure.least.1,
        LayoutNode::Split(split) => split,
    };
    let (first, second) = (
        least(&split.first, axis, measure),
        least(&split.second, axis, measure),
    );
    if split.axis == axis {
        first.saturating_add(second).saturating_add(measure.gap)
    } else {
        first.max(second)
    }
}

/// A block of the layout, to name a divider beside it by.
fn a_block(node: &LayoutNode<Spot>) -> BlockKey {
    match node {
        LayoutNode::Leaf(spot) => spot.member,
        LayoutNode::Split(split) => a_block(&split.first),
    }
}
