//! [`Screen`]: what one client draws.

use phux_core::block::{BlockKey, LayoutNode, Side, Stack, TabKey};

/// What one client draws, worked out from the session and its own choices
/// ([`super::Own::screen`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    /// The tab on screen. Absent when a detached block is shown by itself.
    pub tab: Option<TabKey>,
    /// Its spots. A zoomed one, or a block shown by itself, is the only one.
    /// [`Self::tile`] says where each goes.
    pub layout: LayoutNode<Spot>,
    /// This client's popups to draw over them, the topmost last. They are
    /// here for as long as they exist; close or hide one with a request.
    pub floating: Vec<BlockKey>,
    /// The block that gets what is typed: the topmost popup, else one that is
    /// drawn in a spot above.
    pub focus: BlockKey,
    /// Whether one spot fills the tab, whatever else the tab holds.
    pub zoomed: bool,
}

/// One spot on screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spot {
    /// The block to draw: [`Self::member`], or one of [`Self::guests`] this
    /// client chose instead.
    pub drawn: BlockKey,
    /// The block of the stack that is in front.
    pub member: BlockKey,
    /// Every block of the stack in strip order, the one in front included.
    /// More than one, and the others are hidden behind it.
    pub strip: Vec<BlockKey>,
    /// Blocks that can be drawn here instead of [`Self::member`], such as the
    /// conversation of a terminal. Giving one the keyboard does that.
    pub guests: Vec<BlockKey>,
}

impl Screen {
    /// Every block that is drawn, the popups last.
    #[must_use]
    pub fn drawn(&self) -> Vec<BlockKey> {
        let spots = self.layout.leaves().into_iter();
        let floating = self.floating.iter().copied();
        spots.map(|spot| spot.drawn).chain(floating).collect()
    }
}

/// The spot on one side of `block`'s that shares the longest edge with it,
/// the first of those that share the same.
pub(super) fn nearest(layout: &LayoutNode<Stack>, block: BlockKey, side: Side) -> Option<&Stack> {
    let mut spots = Vec::new();
    draw(layout, WHOLE, &mut spots);
    let (own, _) = spots.iter().find(|(_, stack)| stack.holds(block))?;
    // Which spots touch is exact; only how much they share is rounded.
    let touching = phux_core::block::neighbors(layout, block, side)?;
    let along = usize::from(side.axis() == phux_core::block::Axis::Row);
    let shared = |stack: &Stack| {
        let found = spots.iter().find(|(_, other)| std::ptr::eq(*other, stack));
        found.map_or(0.0, |(rect, _)| {
            let (a, b) = (own[along], rect[along]);
            (a.1.min(b.1) - a.0.max(b.0)).max(0.0)
        })
    };
    let mut best = None;
    for stack in touching {
        let length = shared(stack);
        if best.is_none_or(|(_, longest)| length > longest + ROUNDING) {
            best = Some((stack, length));
        }
    }
    best.map(|(stack, _)| stack)
}

const ROUNDING: f64 = 1e-9;

/// From and to, across and then down.
type Rect = [(f64, f64); 2];

const WHOLE: Rect = [(0.0, 1.0); 2];

fn draw<'a>(node: &'a LayoutNode<Stack>, rect: Rect, out: &mut Vec<(Rect, &'a Stack)>) {
    match node {
        LayoutNode::Leaf(stack) => out.push((rect, stack)),
        LayoutNode::Split(split) => {
            let axis = usize::from(split.axis == phux_core::block::Axis::Column);
            let (from, to) = rect[axis];
            let part = f64::from(split.share.get()) / f64::from(phux_core::block::Share::WHOLE);
            let divider = (to - from).mul_add(part, from);
            let (mut first, mut second) = (rect, rect);
            first[axis].1 = divider;
            second[axis].0 = divider;
            draw(&split.first, first, out);
            draw(&split.second, second, out);
        }
    }
}
