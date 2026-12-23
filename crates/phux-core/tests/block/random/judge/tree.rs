//! A tab's layout as stored, read without the model's own layout code.

use std::collections::BTreeSet;

use phux_core::block::{BlockKey, Side, Tab};
use serde_json::{Map, Value};

#[derive(Debug, Clone, PartialEq)]
pub enum Tree {
    Spot {
        blocks: Vec<BlockKey>,
        front: usize,
        /// Everything else the row says about it.
        rest: Map<String, Value>,
    },
    Cut {
        share: u64,
        /// The axis, and everything else.
        rest: Map<String, Value>,
        first: Box<Self>,
        second: Box<Self>,
    },
}

impl Tree {
    pub fn of(tab: &Tab) -> Self {
        Self::read(serde_json::to_value(&tab.layout).unwrap())
    }

    fn read(mut node: Value) -> Self {
        let node = node.as_object_mut().unwrap();
        if let Some(Value::Object(mut rest)) = node.remove("leaf") {
            let blocks = rest.remove("blocks").unwrap();
            return Self::Spot {
                blocks: serde_json::from_value(blocks).unwrap(),
                front: usize::try_from(rest.remove("front").unwrap().as_u64().unwrap()).unwrap(),
                rest,
            };
        }
        let Some(Value::Object(mut rest)) = node.remove("split") else {
            panic!("neither a leaf nor a split");
        };
        Self::Cut {
            share: rest.remove("share").unwrap().as_u64().unwrap(),
            first: Box::new(Self::read(rest.remove("first").unwrap())),
            second: Box::new(Self::read(rest.remove("second").unwrap())),
            rest,
        }
    }

    pub fn blocks(&self) -> Vec<BlockKey> {
        match self {
            Self::Spot { blocks, .. } => blocks.clone(),
            Self::Cut { first, second, .. } => [first.blocks(), second.blocks()].concat(),
        }
    }

    pub fn holds(&self, block: BlockKey) -> bool {
        self.blocks().contains(&block)
    }

    /// What is left without some blocks: a spot with none goes, and what was
    /// across the divider takes the room.
    pub fn bare(&self, without: &BTreeSet<BlockKey>) -> Option<Self> {
        match self {
            Self::Spot {
                blocks,
                front,
                rest,
            } => {
                let stays = |block: &&BlockKey| !without.contains(*block);
                let ahead = blocks[..*front].iter().filter(stays).count();
                let blocks: Vec<_> = blocks.iter().filter(stays).copied().collect();
                let last = blocks.len().checked_sub(1)?;
                Some(Self::Spot {
                    blocks,
                    front: ahead.min(last),
                    rest: rest.clone(),
                })
            }
            Self::Cut {
                share,
                rest,
                first,
                second,
            } => match (first.bare(without), second.bare(without)) {
                (Some(first), Some(second)) => Some(Self::Cut {
                    share: *share,
                    rest: rest.clone(),
                    first: Box::new(first),
                    second: Box::new(second),
                }),
                (one, other) => one.or(other),
            },
        }
    }

    /// Without anything this build does not know.
    pub fn plain(&self) -> Self {
        let mut tree = self.clone();
        tree.forget();
        tree
    }

    fn forget(&mut self) {
        match self {
            Self::Spot { rest, .. } => rest.clear(),
            Self::Cut {
                rest,
                first,
                second,
                ..
            } => {
                rest.retain(|name, _| name == "axis");
                first.forget();
                second.forget();
            }
        }
    }

    /// The same with every block called by another name.
    pub fn renamed(&self, name: &impl Fn(BlockKey) -> BlockKey) -> Self {
        let mut tree = self.clone();
        tree.each_spot(&mut |blocks, _| {
            for block in blocks {
                *block = name(*block);
            }
        });
        tree
    }

    pub fn each_spot(&mut self, change: &mut impl FnMut(&mut Vec<BlockKey>, &mut usize)) {
        match self {
            Self::Spot { blocks, front, .. } => change(blocks, front),
            Self::Cut { first, second, .. } => {
                first.each_spot(change);
                second.each_spot(change);
            }
        }
    }

    /// Set the share of the divider between two blocks. Whether there is one.
    pub fn divide(&mut self, a: BlockKey, b: BlockKey, part: u64) -> bool {
        let Self::Cut {
            share,
            first,
            second,
            ..
        } = self
        else {
            return false;
        };
        if first.holds(a) && first.holds(b) {
            return first.divide(a, b, part);
        }
        if second.holds(a) && second.holds(b) {
            return second.divide(a, b, part);
        }
        *share = part;
        true
    }

    /// Whether `block` alone is on one side of a divider of `part`, with
    /// `beside` on the other: a whole subtree if `edge`, else one spot.
    pub fn has_beside(&self, block: BlockKey, beside: &Self, side: Side, part: u64) -> bool {
        let Self::Cut {
            share,
            rest,
            first,
            second,
        } = self
        else {
            return false;
        };
        let (own, other) = match side {
            Side::Left | Side::Above => (first, second),
            Side::Right | Side::Below => (second, first),
        };
        let axis = match side {
            Side::Left | Side::Right => "row",
            Side::Above | Side::Below => "column",
        };
        let fits = *share == part
            && rest.len() == 1
            && rest["axis"] == axis
            && **own == Self::alone(block)
            && **other == *beside;
        fits || first.has_beside(block, beside, side, part)
            || second.has_beside(block, beside, side, part)
    }

    pub fn alone(block: BlockKey) -> Self {
        Self::Spot {
            blocks: vec![block],
            front: 0,
            rest: Map::new(),
        }
    }

    /// The spot a block shares or has.
    pub fn spot(&self, block: BlockKey) -> Option<&Self> {
        match self {
            Self::Spot { blocks, .. } => blocks.contains(&block).then_some(self),
            Self::Cut { first, second, .. } => first.spot(block).or_else(|| second.spot(block)),
        }
    }
}
