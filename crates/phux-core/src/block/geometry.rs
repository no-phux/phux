//! Which spots touch which, from the rectangles a layout draws.
//!
//! Positions are fractions of the tab, worked out from the shares alone:
//! every device gets the same answer whatever its size in cells. They are
//! exact ([`Part`]), so two edges meet when they are equal and never because
//! they are close.

use super::layout::{Axis, LayoutNode, Share, Side, Stack};
use crate::keys::BlockKey;

/// Every stack touching any part of one side of `block`'s spot.
///
/// In order along that side: top to bottom, or left to right. `None` when
/// `block` is not in `layout`. A stack counts whole, whichever block is in
/// front.
///
/// This answers a request that names a direction, which must not guess
/// between several. Moving keyboard focus is a different question: it picks
/// one, by what that client shows.
#[must_use]
pub fn neighbors(layout: &LayoutNode<Stack>, block: BlockKey, side: Side) -> Option<Vec<&Stack>> {
    let mut spots = Vec::new();
    draw(layout, Rect::whole(), &mut spots);
    let (own, _) = spots.iter().find(|(_, stack)| stack.holds(block))?;
    let touching = spots
        .iter()
        .filter(|(rect, _)| own.touches(rect, side))
        .map(|(_, stack)| *stack)
        .collect();
    Some(touching)
}

/// Every stack under `node` with the rectangle it is drawn in, the first side
/// of each split before the second. All neighbors on one side sit across one
/// divider, so among them this is their order along it.
fn draw<'a>(node: &'a LayoutNode<Stack>, rect: Rect, out: &mut Vec<(Rect, &'a Stack)>) {
    match node {
        LayoutNode::Leaf(stack) => out.push((rect, stack)),
        LayoutNode::Split(split) => {
            let (first, second) = rect.divide(split.axis, split.share);
            draw(&split.first, first, out);
            draw(&split.second, second, out);
        }
    }
}

/// A rectangle inside a tab whose width and height are both one.
#[derive(Debug, Clone)]
struct Rect {
    across: Span,
    down: Span,
}

impl Rect {
    fn whole() -> Self {
        Self {
            across: Span::whole(),
            down: Span::whole(),
        }
    }

    fn divide(self, axis: Axis, share: Share) -> (Self, Self) {
        let Self { across, down } = self;
        match axis {
            Axis::Row => {
                let (left, right) = across.divide(share);
                let beside = |across| Self {
                    across,
                    down: down.clone(),
                };
                (beside(left), beside(right))
            }
            Axis::Column => {
                let (upper, lower) = down.divide(share);
                let above = |down| Self {
                    across: across.clone(),
                    down,
                };
                (above(upper), above(lower))
            }
        }
    }

    /// Whether `other` lies against this rectangle's `side`, sharing more
    /// than a corner.
    fn touches(&self, other: &Self, side: Side) -> bool {
        let (own, theirs) = match side.axis() {
            Axis::Row => (&self.across, &other.across),
            Axis::Column => (&self.down, &other.down),
        };
        let meets = if side.is_first() {
            theirs.end() == own.start
        } else {
            own.end() == theirs.start
        };
        meets
            && match side.axis() {
                Axis::Row => self.down.overlaps(&other.down),
                Axis::Column => self.across.overlaps(&other.across),
            }
    }
}

/// A stretch of one axis.
#[derive(Debug, Clone)]
struct Span {
    start: Part,
    length: Part,
}

impl Span {
    fn whole() -> Self {
        Self {
            start: Part::default(),
            length: Part(vec![1]),
        }
    }

    fn end(&self) -> Part {
        self.start.plus(&self.length)
    }

    fn divide(&self, share: Share) -> (Self, Self) {
        let length = self.length.times(share);
        let second = Self {
            start: self.start.plus(&length),
            length: self.length.times(share.rest()),
        };
        let first = Self {
            start: self.start.clone(),
            length,
        };
        (first, second)
    }

    fn overlaps(&self, other: &Self) -> bool {
        self.start < other.end() && other.start < self.end()
    }
}

/// An exact fraction in base [`Share::WHOLE`]: `[1]` is one, `[0, 5000]` is
/// a half, `[0, 5000, 1]` is a half and a hundred-millionth. A share is one
/// digit, so nesting adds digits and never rounds. Without trailing zeros
/// each value has one form and the derived order is the order of the values.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Part(Vec<u16>);

impl Part {
    fn plus(&self, other: &Self) -> Self {
        let digit = |part: &Self, at| part.0.get(at).copied().unwrap_or(0);
        let mut out = vec![0; self.0.len().max(other.0.len())];
        let mut carry = 0;
        for (at, slot) in out.iter_mut().enumerate().rev() {
            let sum = digit(self, at) + digit(other, at) + carry;
            *slot = sum % Share::WHOLE;
            carry = sum / Share::WHOLE;
        }
        // Nothing drawn lies past the tab's far edge, which is one.
        debug_assert_eq!(carry, 0, "a position past the tab");
        Self::trimmed(out)
    }

    /// `share` of this fraction: its digits times the share's, one place
    /// down.
    fn times(&self, share: Share) -> Self {
        let whole = u32::from(Share::WHOLE);
        let mut out = vec![0; self.0.len() + 1];
        let mut carry = 0;
        for (at, digit) in self.0.iter().enumerate().rev() {
            let product = u32::from(*digit) * u32::from(share.get()) + carry;
            out[at + 1] = u16::try_from(product % whole).unwrap_or_default();
            carry = product / whole;
        }
        debug_assert_eq!(carry, 0, "a length past the tab");
        Self::trimmed(out)
    }

    fn trimmed(mut digits: Vec<u16>) -> Self {
        let used = digits.iter().rposition(|d| *d != 0).map_or(0, |at| at + 1);
        digits.truncate(used);
        Self(digits)
    }
}
